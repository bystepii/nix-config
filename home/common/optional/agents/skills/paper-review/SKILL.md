---
name: paper-review
description: "Use when reviewing a paper, proposal, or draft against a repeatable rubric, especially systems and computer-science conference submissions."
metadata:
  origin: ECC
---

# Paper Review

Source: https://github.com/affaan-m/ECC/blob/main/skills/scientific-thinking-scholar-evaluation/SKILL.md

A repeatable review of a paper, thesis chapter, proposal or draft. Default to a
systems conference submission: claim, design, implementation, evaluation,
artifact.

## Scope

Identify the artifact first: full conference paper, short paper, workshop
paper, thesis chapter, proposal, or camera-ready. Then pick:

- **comprehensive**: every applicable dimension
- **targeted**: one or two, e.g. evaluation or citations
- **comparative**: several works against the same rubric

## Rubric (1-5, `N/A` when out of scope)

5 excellent and publication-ready; 4 good, minor fixes; 3 adequate but with
real gaps; 2 weak, needs substantial revision; 1 major validity or clarity
problem. A score without a sentence of evidence is not a review.

### 1. Problem and Contribution

- Is the problem specific and is it still open?
- Is the contribution stated as a falsifiable claim, not a feature list?
- Are scope and assumptions explicit (fail-stop model, network assumptions,
  workload class)?
- Does the claimed contribution match what was built and measured?

### 2. Context and Positioning

- Is related work covered and synthesized, not listed?
- Are the closest systems compared on mechanism, not on citation count?
- Is the gap real, or does an existing system already solve it under the same
  assumptions?
- Are the newest relevant results included?

### 3. Design

- Does the design follow from the problem, or is it a bag of techniques?
- Are the mechanisms explained well enough to reimplement?
- Are trade-offs and failure modes stated?
- Is there a simple baseline design that would have worked, and is it
  considered?

### 4. Implementation

- Is the prototype described (language, LOC, dependencies, what was stubbed)?
- Are known limitations of the implementation disclosed?
- Is the artifact available and does it build?

### 5. Evaluation

This is where most systems papers fail. Check:

- **Metric**: is each metric defined (unit, percentile, aggregation) and does
  it measure the claimed property?
- **Baselines**: are they current, tuned, and is there a simple strawman?
  A weak baseline is a validity problem, not a scoping choice.
- **Fairness**: same hardware, toolchain, flags, inputs, cache state and
  isolation for all systems?
- **Statistics**: at least 5-10 repetitions, median or mean with a spread, tail
  latency, not one run and not the best run?
- **Load**: is the comparison at fixed throughput, fixed latency, or
  saturation? Mixing these is a category error.
- **Faults and scale**: for distributed systems, node count, topology, failure
  injection, and whether tail latency is measured under load.
- **Ablation**: does each component earn its place?
- **Sensitivity**: does the result hold when a knob moves?
- **Overheads**: is the harness cost accounted for and small?

Cross-check the numbers against tables and figures. A claim in the abstract
that the evaluation does not show is a critical finding.

### 6. Reproducibility and Artifact

- Commit, kernel, hardware, toolchain, config and exact commands given?
- Are raw results or an artifact link provided?
- Could a reader rerun the headline experiment?

### 7. Limitations and Validity

- Are limitations specific (workload, scale, hardware, assumptions) rather
  than "we leave this to future work"?
- Are threats to internal, external, construct and conclusion validity named?
- Is speculation separated from demonstrated results?

### 8. Writing and Structure

- Does the argument follow the claim?
- Are figures readable and captioned with the conditions and N?
- Is notation consistent?
- Is the abstract accurate about what was measured?

### 9. Citations

- Does each cited work support the attached claim?
- Primary source where possible; reviews and preprints labeled?
- Metadata and links correct?

## Process

1. Abstract, introduction, figures, conclusion: write the claimed contribution
   in one sentence, in your own words.
2. Design and implementation: is the mechanism coherent?
3. Evaluation: is the claim demonstrated, and are the baselines fair?
4. Check the three strongest claims against the cited sources and the tables.
5. Score the dimensions.
6. Separate blockers (reject-level) from suggestions.
7. End with the concrete edits or experiments that would change your mind.

## Output Template

```markdown
# Review: <Title>

## Summary
<3-5 sentences, neutral, what the paper does and claims>

## Overall
- Score: <1-5>
- Confidence: <high | medium | low>
- Recommendation: <accept | weak accept | borderline | weak reject | reject>

## Strengths
- <claim, with section or figure reference>

## Weaknesses
- <claim, with section, table, or line reference; why it matters>

## Dimension Scores
| Dimension | Score | Evidence |
| --- | ---: | --- |
| Problem and contribution |  |  |
| Context |  |  |
| Design |  |  |
| Implementation |  |  |
| Evaluation |  |  |
| Reproducibility |  |  |
| Limitations |  |  |
| Writing |  |  |
| Citations |  |  |

## Questions for the Authors
- <question whose answer would change the score>

## Required Changes
## Optional Changes
```

## Pitfalls

- Scoring as a substitute for evidence; every score needs a citation.
- Penalizing a paper for a dimension outside its scope.
- Treating venue, citation count or author reputation as quality.
- Accepting abstract claims the evaluation does not support.
- Rewarding a system for beating a strawman, or punishing it for an honest
  negative result.
- Confusing "I would have built it differently" with a flaw.

Adapted from `affaan-m/ECC` (MIT).
