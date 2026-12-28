# Three window styles (0.2.0)

**Done**
- `felt` (default), `comic` and `simple`, chosen with `yaho style`, for the login, passkey and vault windows.
- Pictures in `crates/yaho-window/art`, moods and panel colours in `mascot.rs`.
- The extension's button sleeps while the browser handles passkeys.
- Checked: clippy, tests, `nix build .#desktop`, and screenshots on GTK 4.18 of the login states by day and night, plus one each of the passkey window, the vault and the simple style.

**Next**
- `/tflow-work` an `.rpm` for openSUSE with a Download button, then a window that works on GNOME (order in `PLAN.md`).
- Then the vault manager: add, edit and delete logins, with a backup before every save.

**Open**
- The website's demo window still shows the old card.
- Not seen yet: the new windows on a real desktop, and the extension button while asleep.
