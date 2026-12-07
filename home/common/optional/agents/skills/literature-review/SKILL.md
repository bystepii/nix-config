---
name: literature-review
description: "Use when finding, screening, synthesizing, and citing a body of academic literature for a paper, thesis, or related-work section."
metadata:
  origin: ECC
---

# Literature Review

Source: https://github.com/affaan-m/ECC/blob/main/skills/scientific-thinking-literature-review/SKILL.md

Use this skill for a literature review that can be defended: a reproducible
search, explicit screening, structured extraction, and citations checked
against the source. Default to computer science, distributed systems and
conference papers unless the task says otherwise.

## Review Types

- **Narrative**: orientation and framing; no reproducibility claim.
- **Scoping**: maps methods, systems and evidence gaps; the usual choice for a
  new research area or a first paper.
- **Systematic**: protocol fixed before searching, reproducible queries,
  explicit inclusion and exclusion with reasons.
- **Meta-analysis**: systematic review plus quantitative aggregation; rare in
  systems, common for microbenchmark or user-study results.

If the rigor level is unspecified and the output feeds a paper claim, ask. Do
not claim systematic rigor for a narrative pass.

## 1. Define the Question

For systems work, write the question as:

- **workload or setting** (e.g. geo-replicated key-value store, 3 regions)
- **mechanism or intervention** (e.g. lease-free consensus)
- **baseline** (e.g. Raft with leader leases)
- **metric** (e.g. p99 commit latency at fixed throughput)

"Linearizability" or "low latency" is not a metric. Name the workload, the
percentile and the load.

## 2. Plan the Search

Fix before collecting:

- databases and venues
- date range
- language
- publication types: full paper, short paper, workshop, preprint, thesis
- inclusion and exclusion criteria
- exact query strings

CS source set:

- **DBLP** for venue-accurate CS bibliographies; use it to resolve conference
  and journal names, not to measure impact.
- **arXiv** (cs.DC, cs.NI, cs.OS, cs.PF, cs.DB) for preprints and recent work.
- **OpenAlex** for cross-field discovery, citation counts and open-access
  links (see the `openalex` skill).
- **ACM DL / IEEE Xplore / USENIX** for the camera-ready text.
- **Semantic Scholar or Google Scholar** for forward citation chasing only;
  their rankings are not evidence.

Systems venues worth enumerating explicitly: SOSP, OSDI, NSDI, EuroSys, ATC,
ASPLOS, SIGCOMM, VLDB, ICDE, PODC, DISC, ICDCS, TPDS, TOCS, JOS.

## 3. Log the Search

```markdown
| Source | Date | Query | Filters | Hits | Export |
| --- | --- | --- | --- | ---: | --- |
| DBLP | 2026-12-02 | `venue:OSDI: year:2020-2026: tail latency` | full papers | 34 | BibTeX |
| arXiv | 2026-12-02 | `tail latency replication` | cs.DC, 2020-2026 | 118 | ID list |
| OpenAlex | 2026-12-02 | `search=tail latency replication` | type:proceedings-article | 412 | DOI list |
```

Store raw hits, DOIs and abstracts separately from the prose. The log is the
protocol; without it the review is an opinion.

## 4. Deduplicate

In order: DOI, arXiv ID, exact title, normalized title plus first author and
year. Record how many duplicates were removed. Expect the same paper as
preprint, conference version and journal extension; keep the published version
and note the extension.

## 5. Screen in Stages

1. title
2. abstract
3. full text, at least the evaluation section

Record an exclusion reason for each rejected full text: wrong workload, wrong
mechanism, no baseline, no measurement, not primary research, duplicate,
full text unavailable, outside date range. Screening on the abstract alone
hides papers whose evaluation contradicts their abstract.

## 6. Extract

```markdown
| Paper | Venue/Year | Problem | Mechanism | Workload | Baseline | Metric | Headline result | Artifact | Threats |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
```

For systems papers also record: hardware, cluster size, fault injection,
repetitions, and whether the artifact is public. A missing baseline or a single
run is an extraction finding, not a detail to skip.

## 7. Synthesize

Group by mechanism or by claim, not one paragraph per paper. Separate:

- **agreement**: independent work with consistent results
- **conflict**: same workload, different outcome; check hardware and metric
  definitions before calling one wrong
- **methodological weakness**: unrepresentative workload, unfair baseline,
  no repetitions
- **gaps**: settings nobody measured, assumptions nobody tested

Tag confidence: high (replicated across groups), medium (single group, sound
method), low (preprint, no artifact, single run).

## 8. Verify Citations

Before submitting:

- resolve every DOI, arXiv ID or venue entry; check authors and year
- do not cite a paper for a claim it does not make
- label preprints as preprints and workshops as workshops
- distinguish a journal extension from the conference paper
- check that the numbers you quote are from the version you cite
- prefer primary sources over surveys for technical claims

## Output Template

```markdown
# Literature Review: <Topic>

Review type: <narrative | scoping | systematic>
Search window: <dates>
Sources: <list>

## Question

## Protocol
Inclusion, exclusion, queries.

## Search Log

## Screening
Counts per stage, exclusion reasons.

## Evidence Table

## Synthesis
Agreement, conflict, weakness, gaps.

## Threats to This Review
Coverage, version choice, screening bias.

## References
```

## Pitfalls

- Treating an abstract as evidence for an evaluation claim.
- Mixing preprints and published versions without labels.
- Omitting negative results and conflicting findings.
- Counting citations as quality.
- One database for a broad claim.
- Citing the arXiv version for a number that changed in the camera-ready.
- Reviewing only the papers your advisor already cited; snowball forward and
  backward from two or three key papers to test coverage.

Adapted from `affaan-m/ECC` (MIT).
