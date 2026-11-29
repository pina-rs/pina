---
pina_cli: fix
---

# Keep the Surfnet supervisor out of Surfpool's log

Send the supervisor's own output to `/dev/null` once Surfpool owns the log and reap the lifeline watcher, so a shell `Killed:` job notice can no longer be appended to an early-exit diagnostic.
