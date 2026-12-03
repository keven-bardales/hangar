# Security policy

Hangar runs coding agents with your user's rights, keeps a local socket for its clients and can
serve a page to your phone, so a flaw in it can reach your files and your accounts. Please
report security problems privately.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: open the
[Security tab](https://github.com/keven-bardales/hangar/security) of the repository and click
"Report a vulnerability". Do not open a public issue or pull request for it.

Include what an attacker can do, the steps or a proof of concept, the version or commit and the
operating system. We aim to answer within a week. Once a fix is released, the advisory is
published with credit to you, unless you prefer otherwise.

## Supported versions

Only the latest release gets security fixes. [docs/security.md](docs/security.md) describes
how Hangar protects its socket, its files and the phone client.
