<!-- tflow: 3 -->
# yaho

Face unlock for Linux: `sudo` and app dialogs in one window, with optional passkeys and a password vault. Current work: one look shared by the app and yaho.diantowa.com, then the vault manager and the UI editor.

Rust workspace, GTK4 for the windows, shell for installing, a small browser extension in plain JavaScript. Read `CONTEXT.md` for the parts and words, `PLAN.md` for decisions and their dates, `README.md` for users.

## House style

- On-screen text, docs, commits and Rust comments are in English, short and plain. Comments in shell and Nix files are Indonesian.
- Comments are rare and say why, never what.
- Rust: `anyhow` with a `context` a user can read. Tests sit in the same file, or in `tests/` when they need a chip or another program.
- Few buttons, and nothing happens silently: the camera starts only on a click or Enter.
- Three window styles. `felt` and `simple` follow the GTK theme, and `~/.config/yaho/theme.css` may change them; `comic` has the colours of yaho.diantowa.com. A new window must work in all three.
- Every decision that changes the plan gets a dated line in `PLAN.md`.

## Where things run

| Env | How to reach | Tier | Notes |
| --- | --- | --- | --- |
| Build and test | this computer | 1 | act freely |
| The installed yaho, `/etc/pam.d` | `./install.sh`, needs `sudo` | 3 | real login: the user runs it |
| GitHub `main` | `git push` | 2 | public; runs the checks |
| Release | push a tag `vX.Y.Z` | 3 | users get it: ask first |

Never put a real face, password or passkey store in a test. Never commit an email address or a home folder name.

## Verify

```sh
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked                 # the chip tests skip without a TPM
nix build .#desktop --no-link       # the windows
scripts/release.sh                  # the package; also needs meson, ninja, gtk4-devel
```

The window can be driven without a camera, because it only follows orders from stdin:

```sh
(sleep 2; echo looking; sleep 2; echo yes) | yaho-window ask sudo "wants to run true"
```

States: `waiting looking yes no nobody blocked lost locked wrong-password password checking`. `YAHO_TEST_DIR`, set while building, moves the service's socket, so a stand-in can answer for the camera. Look at real screenshots before calling a visual change done, with GTK 4.18 (openSUSE) too, not only Nix's newer one.

Open: no script in the repo drives the windows and takes the screenshots yet.

## Releasing

One version number, in `Cargo.toml` and `extension/manifest.json`, with a section in `CHANGELOG.md`. The steps are in `README.md`.

## How we work

Work through towa-mode: at the start of a session, load the `towa-mode` skill and follow it. It is in your skills folder (usually `~/.agents/skills/towa-mode/SKILL.md`). If you have no such skill, skip this section.

**Every claim has a source.** Tag what you state as checked (you ran or read it: name the command, file or commit), from the record (cite it), or inferred (say so, and what it rests on). Never present an inference as fact. When you don't know why something is the way it is, in the code or in what the user said, find the reason before you judge or change it: the record first (`/tflow-why`), then one short question. If no reason turns up, say so; don't invent one. Once the next step is clear, take it: don't re-argue settled decisions.

**Code is the truth; comments are claims.** When reading or debugging, follow the code path and run it before you trust a comment, docstring, name or doc. If a comment and the code disagree, the code wins: say so, and fix or delete that comment only if it is inside your change. Never add a comment that narrates what the code does.

**Context budget: aim for 200k tokens, never pass 300k. Managing it is the agent's job, not the user's.** Keep the state in files: before the context nears 200k, write or refresh the handoff (done, next, open decisions) in `docs/` (or the companion), so a compaction or a fresh context loses nothing. Then keep working, first option the harness has: (1) subagents or background agents: coordinate, and run each next ticket in a fresh one with the ticket and the handoff, then check its evidence and gate it here (`tflow-work` step 8); (2) compaction: let the harness compact, or ask the user for `/compact` in one line when you can't trigger it, then continue from the handoff; (3) neither: offer a fresh session with the exact prompt. At 300k, hand off at once and mark where work stopped. You cannot count tokens exactly: treat a compaction, or re-reading files you already read, as a sign you are past 200k.
