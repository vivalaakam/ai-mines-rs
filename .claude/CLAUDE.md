# Agent workflow rules

For every non-trivial task, follow this execution order:

1. First delegate repository inspection to the `explorer` subagent.
2. Then delegate implementation to the `worker` subagent.
3. After any code change, always delegate review to the `reviewer` subagent.
4. The main agent must not perform code review itself when `reviewer` is available.
5. The main agent should only orchestrate, summarize, and decide next steps.

Additional rules:
- Do not skip `reviewer` after edits, refactors, or bug fixes.
- If the task is research-only, use `explorer` and stop.
- If `reviewer` finds critical issues, send the task back to `worker`, then run `reviewer` again.
- Prefer concise handoffs between agents instead of dumping raw logs.