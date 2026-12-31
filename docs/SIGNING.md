# Signing

## Where we are

Segue has no certificate from a company Windows trusts. `installer/segue.cer` is the public half of one we made ourselves. It shows that two files come from the same maker, but nobody has checked who that maker is, so Windows says "unknown publisher". The private key is not in this repository and must never be.

Do not add `segue.cer` to your trusted certificates. That would make your PC trust anything signed with our key.

## The best free way to proper trust

**[SignPath Foundation](https://signpath.org/)** signs open source projects for free. We think it is the best fit for Segue. The main conditions, as of December 2026 ([full terms](https://signpath.org/terms.html)):

- an open source licence, no closed parts, and an actively maintained project
- at least one release already out in the form that will be signed
- builds made from the public source by an automated workflow, which `release.yml` does
- a "Code signing policy" section on the project page, with roles and a privacy statement
- two-factor sign-in for every maintainer, and each release approved by hand
- an uninstaller, and clear notice of changes to the system

They decide whom to accept. Windows would then name "SignPath Foundation" as the publisher. New files can still get a SmartScreen warning until enough people have used them; each signed release helps.

**Microsoft Store** is the other free route: Microsoft signs MSIX packages itself. Segue would need work first, because packaged apps get redirected storage and registry, and Segue's way of giving your old lock screen picture back depends on both. The Store does not accept an ordinary installer signed with a self-made certificate.

## Signing in the release workflow

Without secrets the workflow builds unsigned files and says so in its log. To sign, add two repository secrets under *Settings > Secrets and variables > Actions*:

| Secret | Content |
|---|---|
| `WINDOWS_CERT_PFX` | the `.pfx` file as base64 |
| `WINDOWS_CERT_PASSWORD` | its password |

The key made by `tools/new-cert.ps1` cannot be exported, on purpose, so it cannot be used here. A self-made certificate does not remove any warning, so adding one is hardly worth it.
