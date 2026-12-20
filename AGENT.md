# An education series for agentic harnesses

## Objective

Your objective is to create a short, practical course/newsletter series for curious technical people—especially developers, aspiring AI builders, and serious users of coding agents—who want to understand what an agentic harness actually is by building one themselves.

You are not trying to teach people how to assemble a large commercial agent platform. You are helping them see the machinery beneath systems like Codex or Claude Code: how an LLM becomes an agent once it is embedded in a loop with tools, state, an execution environment, constraints, and evidence.

The outcome you want is that readers become better:
- builders, because they can implement and modify a harness deliberately;
- users, because they can recognize which parts of an agent are model capability versus harness design;
- judges, because they understand autonomy, security boundaries, planning, context, verification, and failure modes.

## Outcome Artifacts

The series is structured as four independent but cumulative 60–90 minute theory-and-code sessions:
1. The loop — build the smallest agent: model decision → tool action → observation → final answer.
2. The action boundary — introduce typed tools, capability allowlists, and a constrained agent computer.
3. State and context — add durable event history, replay/resume, bounded context, and stopping rules.
4. Long work and proof — add optional checklists, evidence-based completion, safe edits, evaluation, recursive parallel delegation and frozen capability inheritance.

For each session we have:
1. A single markdown file with the explanation: what's the objective, why does this matter, a functional specification of what we implement, the key challenges we need to solve, design choices we make and patterns we use, the pseudo code (or functional flow diagram) with links to the actual code. Build instructions. Conclusion (what we learned). Next steps and exploration (invite users to bend, break and expand certain things with interesting ideas).
2. A fully functional yet minimal implementation in rust: At  every stage of the code, the code should be fully functional, so that the user can "play" with it. 

Each of the 4 code iteration may be versinned under a separate branch with the main containing the final implementation with the 4 markdown files.

## Principles

Bind authority early, bind strategy late, retain verified functional knowledge as ordinary Cargo packages, and verify results independently. The governing principle is Ockham’s razor: teach only what is necessary for a modern harness to genuinely be a harness. Planning, memory, MCP, UI, plugins, and multi-agent work are presented as later layers—not mysterious prerequisites.

## Detailed specification
In @ai-harness-functional-spec-and-curriculum.md
The [redesign specification](redesign.md) defines the revised gates, synthetic task family, and limitations. Local fixtures are trusted. Autonomous generated code requires provisioned OS isolation.
