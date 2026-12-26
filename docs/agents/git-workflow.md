# Git Workflow

## Commit signing

- Sign with the OpenPGP key `60CD779496945399`. It is registered on the GitHub account as a signing key, so your commits show as Verified.
- Never change the signing configuration to work around a signing error — that is how this repository's history acquired permanently Unverified commits. The global rule and the meaning of each signing error live in the `git-workflow` skill; read it before touching `gpg.format`, `user.signingkey`, or `commit.gpgsign`.
- Run `git verify-commit <sha>` before pushing. GitHub records a commit's verification state when it is pushed and does not retroactively re-verify, so a bad signature stays Unverified on `main` permanently.

## Branches and messages

- Create a dedicated branch for each change before committing.
- Use branch names with conventional prefixes, for example:
  - `feat/<description>`
  - `fix/<description>`
  - `docs/<description>`
  - `test/<description>`
  - `refactor/<description>`
  - `ci/<description>`
  - `build/<description>`
  - `chore/<description>`
- Do not use the `codex/` branch prefix.
- Commit messages must follow Conventional Commits, for example `fix(loaders): preserve borrow guard lifetime`.
- Pull request titles must also follow Conventional Commits. Prefer using the eventual squash-merge commit title as the PR title.
- GitHub issue titles must be written in title case. Do not use commit-style prefixes like `fix:` / `feat:` / `docs:` in issue titles.
- Open a pull request for review before merging.
- Link pull requests to the relevant issue(s).

## Pushing over SSH

- The pre-push hook runs `lint:pre-push`: it reads the refs being pushed from Git's pre-push hook input and scans only commits new to the actual push destination with gitleaks. Updates use the destination ref's old oid from the hook input; new refs use a bounded `git ls-remote` of the actual push URL to exclude only commits advertised there, never remote-tracking refs from a possibly different fetch URL. Commits fetched from other remotes are still scanned when they are new to the destination. It then runs `lint:format` (`dprint check`) on changed files, including paths with spaces or non-ASCII names. It finishes in seconds, so the heavy checks (`lint:clippy`, `verify:docs`, `security:pina-lint`, `lint:monochange`, `test:all`, `test:idl`, and full-history gitleaks) run in CI on pull requests instead. Malformed hook input or ref resolution failures fail closed; missing destination baselines scan more commits conservatively. `devenv:git-hooks:install` installs this pre-push script directly because prek does not forward pre-push arguments or stdin.
- Run `lint:push` by hand when you want the full local CI suite. It is no longer wired to the pre-push hook.
- Run `bash tests/test-pre-push.sh` inside `devenv shell` to exercise the installed hook in disposable local repositories with local bare remotes only.
- The pre-push hook used to outlive GitHub's six-minute SSH idle timeout, so older `devenv:git-hooks:install` runs set a local `core.sshCommand` keepalive workaround. The hook is now short enough that the workaround is no longer needed or installed; a checkout that still has the setting is harmless.
- If a push exits 141 (SIGPIPE), treat it as "the hook passed and the ref did not move", never as a failed gate. Check the ref with `git ls-remote origin refs/heads/<branch>` and re-run the push. Do not reach for `--no-verify`: it skips the hook rather than working around the transport.
