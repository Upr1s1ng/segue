# Security

Please report security problems privately: open the [Security tab](https://github.com/Upr1s1ng/segue/security) and choose **Report a vulnerability**. Do not open a public issue.

Only the latest release gets fixes.

What matters most here:

- Segue runs as you, never as administrator. It goes online only for updates and, if you turn Depth on for your own pictures, once for a depth model; see [PRIVACY.md](PRIVACY.md).
- An update comes from this repository's releases over HTTPS and runs only if its SHA-256 matches `SHA256SUMS.txt` of the same release. That catches damaged downloads, not someone who can change the releases themselves. Segue never installs a version older than its own.
- It is not part of the sign-in. Windows decides when the PC is unlocked; Segue only draws afterwards. Anything that shows the desktop or takes input while the PC is locked is a serious bug.
- Picture files are untrusted. Windows decodes them, and Segue refuses pictures over 210 megapixels.
- Downloads are not signed by a trusted certificate yet. Compare them with `SHA256SUMS.txt`; see [docs/SIGNING.md](docs/SIGNING.md).
