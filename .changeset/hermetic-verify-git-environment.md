---
pina_cli: fix
---

# Clear inherited git state before the hermetic rebuild

`pina verify --rebuild` clones and inspects a foreign repository, but it inherited whatever `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, and the other variables `git rev-parse --local-env-vars` lists. Git exports those to hooks and child processes so a hook can find the repository it was invoked for, so a rebuild started from a git hook — or any shell that already exports them — pointed its `git init`/`add`/`fetch`/`checkout` at the invoking repository instead of the temporary clone, and failed with `fatal: this operation must be run in a work tree`.

`run_git` now clears the local git environment through the same `sanitize_git_environment` helper the verifiable-build path already uses, so the clone is hermetic regardless of the caller. The `verify_program` unit test that creates its own fixture repository clears the same variables, matching what `git help hooks` prescribes for hooks that operate on a foreign repository.
