// Agent role reminders. V2 drops the agent-switched event from the model
// projection, so `instructions` is the only way to tell the model a role
// changed. Agent frontmatter has no `instructions` field (ConfigAgent.Info at
// opencode 4e517ca), so this plugin sets it for the non-plan primaries.
// shortcut: move these into agent frontmatter if the field is ever accepted.
// Never throws into OpenCode; no network.

const REMINDERS: Record<string, { selected: string; unselected: string }> = {
  fix: {
    selected:
      "You are `fix`. The current agent instructions override anything said in earlier turns; your role may change mid-session. You work solo and must not spawn subagents.",
    unselected: "You are no longer `fix`; its solo restrictions no longer apply.",
  },
  build: {
    selected:
      "You are `build`. The current agent instructions override anything said in earlier turns; your role may change mid-session. You are the coordinator: delegate to subagents and never read, edit, search, or shell the repo yourself.",
    unselected: "You are no longer `build`; its coordinator restrictions no longer apply.",
  },
  "plan-quick": {
    selected:
      "You are `plan-quick`. The current agent instructions override anything said in earlier turns; your role may change mid-session. You inspect the repository directly and must not spawn subagents.",
    unselected: "You are no longer `plan-quick`; its solo restrictions no longer apply.",
  },
}

export default {
  id: "agent-reminders",
  async setup(ctx: any) {
    try {
      if (!ctx?.agent?.transform) return
      await ctx.agent.transform((editor: any) => {
        for (const [id, instructions] of Object.entries(REMINDERS)) {
          editor.update(id, (agent: any) => {
            agent.instructions = instructions
          })
        }
      })
    } catch {
      // A reminder must never break the session.
    }
  },
}
