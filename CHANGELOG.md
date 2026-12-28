# Changes

## 0.1.1

- `yaho update` looks for a newer yaho and installs it. It never looks by itself.
- **Use another device** hands passkeys to your browser for 30 seconds instead of 2 minutes. Before, saving a passkey
  on the next page could still end up at the browser's QR code.
- While your browser is in charge, the yaho button in its toolbar says so. Click it to give passkeys back to yaho at once.

## 0.1.0

- Face unlock for `sudo` and app dialogs, in one window that follows your GTK theme.
- Optional: passkeys for websites in Helium, kept in the TPM chip.
- Optional: search a KeePass vault, read only.
- Installs with one line on openSUSE Leap 16.1.
