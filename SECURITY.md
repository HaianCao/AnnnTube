# Security

## Reporting a problem

Please do not describe a vulnerability in a public issue. Use **Report a
vulnerability** on the repository's Security tab. If that button is not there,
open an issue that only asks for a private contact, without details.

Only the newest release gets fixes.

## What the app relies on

- Updates and the default extension registry are accepted only when signed by
  the release key; an installer must also match the SHA-256 in the signed
  announcement.
- A script extension runs in a sandboxed JavaScript engine. It reaches only the
  domains its manifest lists, and only with the permissions it declares.
- An extension registry other than the default one is not signed by us: add
  only one you trust.
- The local video server listens on `127.0.0.1` only.
- The app listens on the network only while it shows a pairing QR code, for five
  minutes at most. The code works once, what goes between the two computers is
  encrypted with a key that is only in it, and until the user agrees only the
  names of the computers are. Sign-ins are never sent.

A way around any of these is a vulnerability worth reporting.
