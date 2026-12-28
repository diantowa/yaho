# yaho: plan

Status: approved 2026-12-28, face first. Steps 1 to 6 are built; `install.sh` puts them in place. Real infrared scores, a phone photo and the lock screen are still to be tested.

Unlock Linux with your face or finger, in one clear window. Passwords and passkeys come later, in the same project.

**The promise:** it is simple, and it never scans silently. Every request shows who is asking, what for, and that the camera is on. Cancel and the password field are always there.

## Decided

| Topic | Decision |
| --- | --- |
| Code | Our own, in Rust. Shell only for installing and for the waybar panel |
| Reference | Sapa (MIT) may be read; any code copied from it is credited |
| Models | Ready-made: YuNet (MIT) finds the face, SFace (Apache 2.0) recognises it. We train nothing |
| Desktop | mango only |
| System | This laptop first: openSUSE Leap 16.1, Zenbook UX5304MA, SELinux on |
| Works in | Lock screen, `sudo`, app prompts. Login after boot stays password only, because it opens the keyring |
| Camera | Infrared only in version 1. Normal cameras later: opt-in, lock screen only |
| Fingerprint | Through `fprintd`. No drivers of our own |
| Window | GTK4, CPU drawing, started per request (measured here: ~110 ms, ~37 MB) |
| Lock screen | `hyprlock` stays in version 1 and shows our status text |
| Project | Own repo, private until solid, then MIT. Not published anywhere yet |

## Behaviour

- **Lock screen:** waking it starts a scan, with "Looking for you" on screen.
- **`sudo`, app prompts:** the window opens first. The scan starts after Enter.
- **No face for 3 seconds:** the camera turns off and the window waits.
- **5 wrong faces in a row:** only a finger or password works, until one succeeds. A reboot does not reset this.
- **A match** needs two lit frames in a row, of the closest face only.
- **No scan** with the lid closed, for SSH sessions, or for another account.
- **No window possible** (SSH, text console), or yaho broken: the normal text password prompt.

## Parts

```
sudo, app prompt, lock screen
        |
   pam_yaho.so          small, no camera access, always falls back to the password
        | local socket
     yaho-oni  (root)      camera, light, matching, face data, wrong-face counter
        |
   yaho-agent  (you)    shows the window; also the polkit agent for mango
        |
   yaho-window          GTK4, exists only while asking
```

| Part | Job |
| --- | --- |
| `yaho-core` | Camera, infrared light, models, matching. No knowledge of PAM or windows |
| `yaho-oni` | The background service (daemon → demon → *oni*, 鬼). The only part that opens the camera. Starts on demand, stays 3 minutes for speed, then exits. Sandboxed by systemd |
| `pam_yaho` | Asks `yaho-oni`, returns yes or "ignore". Never a hard failure |
| `yaho-agent` | Replaces `polkit-gnome` in the session |
| `yaho` | Commands: `setup`, `status`, `on`, `off`, `add`, `test`; it asks for `sudo` itself |
| `yaho-setup` | Setup window: find camera or reader, add, test, choose places, undo |

Colours and font come from the dots theme through a generated file, with a built-in default.

## Security rules

- Infrared light: only Microsoft's documented control, only with values the camera lists. No guessed commands; that has erased camera firmware on other laptops.
- Subtract the dark frame from the lit one before looking for a face, because phone and monitor screens glow the same in both and cancel out. Not yet tried with a real phone.
- Store face numbers only, never pictures, readable by root only.
- `yaho-oni` checks the caller itself through the socket. It believes a claimed user from root only.
- Models are checked against fixed hashes.

**What it does not protect against:**
- Harmful software already running as you. It can press Enter in our window, just as it could read a typed `sudo` password. The Enter step stops accidental and silent approvals, not malware.
- Printed photos and masks: unknown until we test them.

## Build order

Each step ends with proof on the real laptop before the next one starts.

| # | Step | Proof | Touches the system? |
| --- | --- | --- | --- |
| 1 | Camera and light | Lit and dark frames alternate, 20 of 20 starts (**done**, first picture after ~0.2 s), also after sleep (open) | No |
| 2 | Recognise | You match; a phone photo of you does not. Time per scan written down | No |
| 3 | `yaho-oni` and PAM | Works through a PAM service made only for testing. Killing `yaho-oni` mid-scan falls back to the password | Adds test files only |
| 4 | Window | All states on screen: waiting, scanning, no face, wrong face, locked out, password | No |
| 5 | App prompts and `sudo` | Both work, and the password works with `yaho-oni` stopped | Yes |
| 6 | Lock screen | Unlocks `hyprlock`; typing the password during a scan still works | Yes |
| 7 | Setup window, waybar panel | A fresh setup from zero without a terminal; "undo" restores the old files exactly | Yes |
| 8 | Fingerprint | Add, unlock, remove. **Needs a device with a reader** | Yes |
| 9 | Replace Howdy | The test below | Yes |

**Safety for steps 5 to 9:** back up every login file first, keep a root shell open while changing them, and test the password before closing it. Howdy stays installed, and one command switches back.

### The test before Howdy goes

- 100 real unlocks, at least 95 at the first try, including in the dark (and with glasses, if worn)
- No unlock from other people, printed photos, or a photo on a phone
- Still works after sleep and after a reboot
- The password works with yaho stopped and with yaho broken

## Checked on this laptop

- The infrared camera (`3277:0051`) lists the Windows Hello control, including the blinking mode. Read only; the light has not been switched by us yet.
- polkit 127 runs its helper through a socket, in a sandbox. A local change currently lets it reach the camera for Howdy. yaho does not need that, so it can go in step 9.
- Howdy is used by `sudo`, `sudo-i`, `polkit-1`, `hyprlock`, `vlock` and `gdm-password`. The hyprlock setup in dots runs Howdy's scan outside PAM.
- `fprintd` and `libfprint` are not installed, and no USB fingerprint reader is listed.
- Speed on one test picture, Power Saver, no camera: YuNet + SFace in Rust take ~50 ms once loaded, ~175 ms to load. Howdy takes ~1.3 s from start.

## Still to find out

- Whether SFace is accurate enough on infrared pictures. Its published numbers come from normal photos. This is the biggest unknown, and step 2 answers it.
- Which SELinux rules `yaho-oni` needs (step 3).
- Which device to use for fingerprint tests (step 8). Without one, version 1 ships without fingerprint.

## After version 1

1. **Vault:** `.kdbx` file that KeePassXC can always open; works with the existing KeePassXC browser extension; master password once per boot, then face or finger; synced through adubu; read-only first. Bitwarden stays until it has worked for weeks. Runs as you, never as root. Gets its own round of questions.
2. **Website passkeys** in the vault, replacing `virt-fido2`.
3. **Keyring at login** with the TPM chip.
4. **Our own lock screen** with the same window.
5. **Normal cameras**, then Ubuntu, then KDE and GNOME.

## Changes since approval

- 2026-12-28: the window shows the face first. The password field appears after "Use password", when the face is locked, or when only a password can help. Before, text typed elsewhere while the window opened was sent as a password.
- 2026-12-28: one main button ("Scan now"), a red dot at the top left to close, and the password as a text link. The scan still starts only on click or Enter.
- 2026-12-28: the camera gets 2 seconds to come back (after sleep), with "Waiting for the camera" and "Camera not found" in the window. Only built-in cameras count, because a USB gadget can copy any ID. A real sleep is still to be tested.
- 2026-12-28: easier to install, after reading how Sapa does it. `install.sh` also builds and starts the window. Installing no longer changes the login settings by itself; `yaho setup` and `yaho on` do, try face and password in the same terminal, and undo everything if one fails.
- 2026-12-28: cancelling the window ends the request (`sudo` stops) instead of asking for the password in the terminal. A window that breaks still leads to the password prompt.
- 2026-12-28: the vault has started, step 1 of 5: `yaho-vault` searches, copies and types, and cannot write. No browser extension for now; typing works everywhere but cannot check the site. Next: add and edit (with a backup before every save), then passkeys in place of `virt-fido2`, then sync.
- 2026-12-28: passkeys go through our own small Helium extension (`extension/`), separate from Pitto, because Pitto lets agents control the browser. It uses `chrome.webAuthenticationProxy`, so Helium shows no dialog of its own. Tried in a throwaway profile with a local page: no-passkey message, registering, signing in with a valid signature. `virt-fido2` stays for other browsers.
- 2026-12-28: `yaho-passkey` answers the extension: `yaho-fido` (requests, TPM, storage in virt-fido2's format) and a window with site and account. No service keeps running; the browser starts it per request. Tested in a throwaway Helium with a stand-in camera. Still to do: real face, webauthn.io, passkeys.io, one real account.
- 2026-12-28: tried by the user in their own Helium: on passkeys.io yaho's window opens instead of the QR code. Saving a passkey there is still to be tried.
- 2026-12-28: the window takes its colours from the GTK theme, light or dark. `~/.config/yaho/theme.css` still wins. MIT licence added.
- Next update: a vault manager (add, edit and delete logins, with a backup before every save) and a UI editor (change how the window looks, without writing CSS). The passkey extension stays optional.
- 2026-12-28: one-line install. `get.sh` downloads a package made by `scripts/release.sh` (openSUSE's own GTK, `gtk4-layer-shell` included), so users need no Rust or Nix. Only openSUSE Leap 16.1 for now. `yaho remove` works without the source. Tested with a local file and private copies of the system folders. The package carries the licences of everything in it. Public packages are built by GitHub, not on a laptop. The GitHub workflow has never run yet.
- 2026-12-28: 0.1.1. "Use another device" paused yaho for every site for 2 minutes, so saving a GitHub passkey ended at the QR code. Now 30 seconds, shown on a toolbar button that ends it at once. Releases work as in dragizy: one version number, notes from CHANGELOG.md, checks on every push, and `yaho update`.
- 2026-12-28: 0.2.0. Three window styles, chosen by the user: `felt` (default) puts the website's felt creature where the face icon was and follows the GTK theme; `comic` has the website's comic panels and colours; `simple` is the calm window from before. The art is in `crates/yaho-window/art`. The UI editor will build on these styles.
- 2026-12-28: how people get yaho. Newcomers from Windows expect a Download button, not a command, so packages come next to `curl`: first an `.rpm` for openSUSE, then Ubuntu's `.deb` together with a window that works on GNOME (it has no layer-shell), then Fedora, then the AUR. A system gets a button only after a real login worked on it.
