// Local retro telemetry: one JSONL line per permission, compaction, and error
// event. Never throws into OpenCode; no network.

import { appendFile, mkdir } from "node:fs/promises"
import { homedir } from "node:os"
import { join } from "node:path"

const EVENTS = [
  "permission.asked",
  "permission.replied",
  "session.compaction.started",
  "session.compaction.ended",
  "session.compaction.failed",
  "session.status",
  "session.execution.failed",
  "session.step.failed",
  "session.tool.failed",
]

const MAX = 500
const SECRET = /(?:^|[_-])(?:key|token|secret|pass(?:word)?|credential|auth)(?:$|[_-])/i

function redact(value: unknown): string | undefined {
  if (value === undefined || value === null) return undefined
  let text = typeof value === "string" ? value : JSON.stringify(value)
  if (!text) return undefined
  text = text
    .replace(/\b(--?[A-Za-z0-9-]*(?:token|password|passwd|secret|api-key|apikey|auth)[A-Za-z0-9-]*)(?:=|\s+)\S+/gi, "$1=[redacted]")
    .replace(/\b(Bearer\s+)[A-Za-z0-9._~+/=-]+/gi, "$1[redacted]")
    .replace(/(https?:\/\/[^/\s:@]+):[^/\s@]+@/g, "$1:[redacted]@")
    .replace(/\b([A-Za-z_][A-Za-z0-9_]*)=("[^"]*"|'[^']*'|\S+)/g, (match, key, val) =>
      SECRET.test(key) ? `${key}=[redacted]` : match,
    )
    .replace(
      /("(?:[^"]*(?:key|token|secret|pass(?:word)?|credential|auth)[^"]*)"\s*:\s*)"(?:[^"\\]|\\.)*"/gi,
      '$1"[redacted]"',
    )
  return text.length > MAX ? `${text.slice(0, MAX)}...[truncated]` : text
}

type Pending = { tool?: string; resource?: string }

// setup() runs again on plugin reload and on every new subscriber; one stream
// per process is enough, otherwise every event is appended once per setup.
let started = false
const DEDUP_MAX = 1000

function toLine(event: any, pending: Map<string, Pending>): Record<string, unknown> | undefined {
  const data = event?.data ?? {}
  if (event?.type === "session.status" && (!data.status || data.status.type === "busy")) return undefined

  const line: Record<string, unknown> = {
    ts: new Date(typeof event?.created === "number" ? event.created : Date.now()).toISOString(),
    event: event?.type,
    sessionID: data.sessionID,
    agent: data.agent,
    messageID: data.assistantMessageID ?? data.source?.messageID ?? data.messageID,
    tool: data.tool ?? data.name ?? data.action,
  }

  const resource = data.resources?.[0] ?? data.url ?? data.command ?? data.path
  if (resource !== undefined) line.resource = redact(resource)

  if (event?.type === "permission.asked") {
    line.decision = "ask"
    if (data.id) pending.set(data.id, { tool: data.action, resource: data.resources?.[0] })
  }
  if (event?.type === "permission.replied") {
    const request = pending.get(data.requestID)
    pending.delete(data.requestID)
    if (request?.tool) line.tool ??= request.tool
    if (request?.resource !== undefined) line.resource ??= redact(request.resource)
    line.decision = data.reply
  }

  if (event?.type === "session.status") line.status = data.status.type
  if (data.error) line.error = redact(data.error.message ?? data.error)
  if (event?.type === "session.status" && data.status.message) line.error ??= redact(data.status.message)

  // Bound the correlation map; asks that never get a reply are rare.
  if (pending.size > 1000) pending.delete(pending.keys().next().value)

  return line
}

export default {
  id: "retro-log",
  setup(ctx: any) {
    try {
      if (started) return
      if (!ctx?.event?.subscribe) return
      started = true
      const dir = join(homedir(), ".cache", "opencode-retros")
      const file = join(dir, "events.jsonl")
      const pending = new Map<string, Pending>()
      const seen = new Set<string>()
      const controller = new AbortController()
      let ready = false

      const write = async (line: Record<string, unknown>) => {
        try {
          if (!ready) {
            await mkdir(dir, { recursive: true, mode: 0o700 })
            ready = true
          }
          await appendFile(file, JSON.stringify(line) + "\n", { mode: 0o600 })
        } catch {
          // Telemetry must never break the session.
        }
      }

      const run = async () => {
        try {
          for await (const event of ctx.event.subscribe({
            types: EVENTS,
            signal: controller.signal,
          })) {
            const line = toLine(event, pending)
            if (!line) continue
            // Collapses only exact re-deliveries: same ts + messageID + resource.
            const key = `${line.event}|${line.ts}|${line.messageID ?? ""}|${line.resource ?? ""}`
            if (seen.has(key)) continue
            seen.add(key)
            if (seen.size > DEDUP_MAX) seen.delete(seen.values().next().value as string)
            await write(line)
          }
        } catch {
          // Closed or unavailable stream: stay silent.
        }
      }

      void run()
      return () => {
        // Reset only on cleanup; a second setup() without it still returns early.
        controller.abort()
        started = false
      }
    } catch {
      return
    }
  },
}
