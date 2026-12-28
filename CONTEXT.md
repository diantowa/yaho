# Context

| Word | Meaning |
| --- | --- |
| yaho | The project, and the small mountain creature on the window. It answers when you call |
| oni | `yaho-oni`, the root service. The only part that opens the camera and reads face data |
| agent | `yaho-agent`, runs as the user. Opens the window for `sudo` and is the polkit agent |
| state | What the window shows: `State` in `crates/yaho-window/src/lib.rs` |
| style | How the window looks: `felt`, `comic` or `simple`, one word in `~/.config/yaho/style` |
| mood | The picture, words and panel colours for a state: `crates/yaho-window/src/mascot.rs`, `art/` |
| pause | 30 seconds in which the browser, not yaho, handles passkeys |

| Where | What |
| --- | --- |
| `crates/yaho-core` | Camera, infrared light, face models, matching |
| `crates/yaho-oni` | The service, its socket, counting wrong faces |
| `crates/pam-yaho` | The login module. Cancel stops the request; anything broken falls back to the password |
| `crates/yaho-agent` | Between PAM or polkit and the window |
| `crates/yaho-window` | Three windows: login (`main.rs`), passkeys (`passkey.rs`), vault (`vault.rs`). Shared look: `lib.rs`, `style.css`, `art/` |
| `crates/yaho-fido` | Passkeys: requests, TPM chip, storage shared with virt-fido2 |
| `crates/yaho-kdbx` | Reads KeePass files |
| `crates/yaho` | The command `yaho` |
| `extension` | Hands passkey requests from Helium to `yaho-passkey` |
| `system`, `install.sh`, `get.sh` | Login settings, service, installing |

The diagrams are in `README.md`, "How it works".
