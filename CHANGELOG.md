# Changes

## 0.2.0

- The window has three styles. **felt** is new and the default: the yaho of [yaho.diantowa.com](https://yaho.diantowa.com)
  in place of the face icon, in the colours of your GTK theme. It sleeps until you call, looks out while the camera is on,
  and says yaho when it knows you.
- **comic** is new too: yaho in the website's comic panels and colours, by day and by night.
- **simple** is the window as it was. `yaho style simple` brings it back.
- The window shows the whole command before you allow it. Long ones scroll; before, the end was cut off without a word.
- The face in the window keeps still if you turned animations off in GTK.
- The window no longer flickers after a wrong face or password.
- The browser extension has an icon, which sleeps while your browser handles passkeys.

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
