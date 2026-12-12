# Local agent workflow

## Spec caching for subagents

When implementing or reviewing a large spec (e.g., `#12`), fetch its body once and write it to a scratch file outside the repo (such as the conversation scratch directory), then pass that file path as the context pointer to implementer and read-only reviewer subagents. This avoids repeated large `gh issue view` calls and lets offline `research` subagents read the full spec directly.

## Docker preflight for DB-backed tickets

Before launching implementer subagents on tickets with PostgreSQL migrations or repository integration tests (`#14`–`#19`), run a quick preflight check (`docker info`) to confirm the Docker daemon is running so DB-dependent runs fail fast rather than mid-implementation.
