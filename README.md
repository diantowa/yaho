# yaho

[yaho.diantowa.com](https://yaho.diantowa.com)

**Like Windows Hello, for Linux.** Use your face for `sudo` and app dialogs, in one clear window.

- **It never scans silently.** The camera starts only when you press **Scan now**.
- **Your password always works.** Esc cancels the whole request.
- **Everything stays on your laptop.** Pictures are never saved.

| Part | State |
| --- | --- |
| Face unlock for `sudo` and app dialogs | Works |
| [Passkeys for websites](#optional-passkeys-for-websites) | Optional, early |
| [Password vault](#optional-password-vault) | Optional, early, read only |
| Login screen and lock screen | Not yet |

## What you need

- A laptop with a **built-in Windows Hello infrared camera**. Normal webcams don't work.
- A 64-bit Intel or AMD computer.
- A Wayland desktop that supports layer-shell, such as mango or Sway. GNOME doesn't have it.
- openSUSE Leap 16.1 with GTK 4. Other systems come later, one by one.

Tried on one laptop so far: Zenbook UX5304MA with mango.

## Set up

**1. Install.** One line, without `sudo`:

```sh
curl -fsSL https://raw.githubusercontent.com/diantowa/yaho/main/get.sh | sh
```

It downloads a ready-made yaho, checks that the file is intact and that your camera fits, and then asks for your password. You can [read the script](get.sh) first.

**2. Teach it your face.** This starts by itself after the first install. Follow the hints in the terminal. It then tries your face and your password. If one of them fails, your old login settings come back by themselves.

**3. Check it.**

```sh
yaho status
sudo -k; sudo true   # yaho's window should open
```

That's all. Passkeys and the vault below are extras.

**Update:** run `yaho update`. Your face and settings stay.

**Remove:** run `yaho remove`. Your old login settings come back. Your face data stays until you delete it with `sudo rm -r /var/lib/yaho`.

## Everyday commands

```sh
yaho status     # what works and what is missing
yaho add        # learn your face again
yaho off        # stop using your face
yaho on         # use it again
yaho style      # how the window looks
yaho update     # get the newest version
```

If the camera isn't found, `yaho scan` says why. `yaho help` lists the rest.

## Optional: passkeys for websites

**Skip this if you don't need extra passkeys.** Face unlock works without it, and so does your current way of signing in to websites.

With it, Helium asks yaho when a site wants a passkey. You see the site and the account, and confirm with your face. No QR code.

**Set it up,** after installing yaho:

1. Open `helium://extensions` and turn on **Developer mode**.
2. Choose **Load unpacked** and pick the folder `/usr/local/share/yaho/extension`.
3. Try it on [webauthn.io](https://webauthn.io): register a made-up name, then sign in.

It needs a TPM 2.0 chip that your user may use. If yaho says it isn't reachable, run `sudo usermod -aG tss $USER`, then log out and in.

**Good to know:**

- These passkeys can't leave this laptop, not even as a backup. **Keep a second way to sign in to every account.**
- **Use another device** brings Helium's own dialog back for 30 seconds, for a phone or a USB key. Try again on the site in that time. To go back sooner, click the yaho button in the toolbar.
- If yaho can't answer, Helium's own dialog comes back for 30 seconds.
- Passkeys suggested inside a login field don't work. Use the site's passkey button.
- Passkeys are shared with `virt-fido2`, if you have it. While it runs, Helium's own dialog may first say "Try a different security key".

**To stop using it,** remove the extension in `helium://extensions`. Your passkeys stay on the laptop.

## Optional: password vault

`yaho-vault` searches a KeePass file (`.kdbx`). It can't change the file yet.

```sh
yaho-vault FILE.kdbx
```

The first start asks for the master password. After that, start it again and it opens with your face, until you log out.

- **Enter** copies the password. It clears after 30 seconds and stays out of the clipboard history.
- **Ctrl+Enter** types username, Tab and password into the window you came from. Check that it is the right site first: yaho can't.
- **Ctrl+U** copies the username.

It types with `wtype`: `sudo zypper install wtype`.

To try it with fake passwords, in a copy of this repository:

```sh
scripts/test-vault.sh ~/.local/share/yaho/vault.kdbx   # master password: test
yaho-vault
```

## Three styles

```sh
yaho style felt     # the felt yaho, in your own colours
yaho style comic    # yaho in comic panels, in the colours of yaho.diantowa.com
yaho style simple   # calm and small, in your own colours
```

The next window uses it. Nothing needs a restart. **felt** is what you get at first. **comic** has a day and a night version and follows your desktop.

**felt** and **simple** are made to fit your desktop, through **GTK4**:

- **Colours** come from your GTK4 theme, or from `~/.config/gtk-4.0/gtk.css`.
- **Light or dark** follows your desktop if the theme doesn't name its own colours.

All three use your GTK font.

To change these two for yaho alone, write `~/.config/yaho/theme.css`. Only name what you want to change:

```css
@define-color y_bg #000000;         /* window */
@define-color y_text #f5e0dc;
@define-color y_accent #fab387;     /* while scanning */
@define-color y_button #fab387;     /* main button */
@define-color y_on_button #000000;  /* its text */
@define-color y_ok #a6e3a1;
@define-color y_error #f38ba8;
window { font-family: "JetBrains Mono"; }
```

## How it works

```mermaid
flowchart LR
    ask["sudo or app dialog"] --> pam["pam_yaho.so"]
    pam --> window["yaho window"]
    window -->|Scan now| oni["yaho-oni service"]
    window -->|Use password| pass["Normal password check"]
    window -->|Esc| stop["Cancelled"]
    oni --> cam["Infrared camera and light on"]
    cam --> face["Compare with your face"]
    face -->|match| ok["Unlock"]
    face -->|no match| window
    pass --> ok
```

Only `yaho-oni` may read your face data. It runs as root, without network access. The window runs as you and only shows what is going on.

The optional passkeys take another way in:

```mermaid
flowchart LR
    site["Website"] --> ext["yaho extension in Helium"]
    ext --> window["yaho window: site and account"]
    window -->|face or password| tpm["TPM chip signs"]
    tpm --> done["Signed in"]
    window -->|Use another device| own["Helium's own dialog"]
```

## Safety

- Your face is saved as numbers in `/var/lib/yaho`, which only root can read.
- Cameras you plug in are not used, because a gadget could pretend to be one.
- After 5 wrong faces in a row, only your password works.
- If the window can't open, you get the normal password prompt.
- **Printed photos and masks have not been tested yet.** A face is handy, but your password is still the stronger lock.

## Build it yourself

You need [Rust](https://rustup.rs), [Nix](https://nixos.org/download) (it builds the window) and these packages:

```sh
sudo zypper install gcc curl pam-devel checkpolicy
```

Then, in a copy of this repository:

```sh
./install.sh             # build and install; run it again to update
scripts/release.sh       # make the package for the one-line install, without Nix
```

**Making a release:**

1. Set the new version in `Cargo.toml` and `extension/manifest.json`, and run `cargo build`.
2. Add it to [CHANGELOG.md](CHANGELOG.md). That text becomes the release notes.
3. Push, then push a tag with the same number, such as `v0.1.1`. GitHub tests, builds, signs where it was built, and publishes.

`yaho update` and the one-line install always use the newest release.

## Next update

- **Vault manager:** add, edit and delete logins, with a backup before every save.
- **UI editor:** change how yaho's window looks without writing CSS.

[PLAN.md](PLAN.md) has the full plan and every decision so far.

## License

[MIT](LICENSE). The two face models are downloaded while installing and have their own licences: YuNet (MIT) and SFace (Apache 2.0), both from [OpenCV Zoo](https://github.com/opencv/opencv_zoo).

Making it easy to install was inspired by [Sapa](https://github.com/azvyae/sapa).
