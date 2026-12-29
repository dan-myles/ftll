# Install

[GitHub Releases](https://github.com/dan-myles/ftll/releases) offers FTLL.app and the
`ftll` command for Apple silicon Macs, and `ftll` for Linux x86_64 and arm64.
`install.sh` checks `SHA256SUMS`, installs the app on macOS in /Applications (or
~/Applications), and puts `ftll` on your PATH. Services are optional.

```sh
curl -fsSL https://github.com/dan-myles/ftll/releases/latest/download/install.sh | bash                    # the app only; it asks for this Mac's role
curl -fsSL https://github.com/dan-myles/ftll/releases/latest/download/install.sh | bash -s -- --up         # this machine runs your construct and your threads
curl -fsSL https://github.com/dan-myles/ftll/releases/latest/download/install.sh | bash -s -- --commander  # a construct alone
curl -fsSL https://github.com/dan-myles/ftll/releases/latest/download/install.sh | bash -s -- --satellite 'ftll://…'  # a headless Mac satellite (add --cli for no app)
```

| Flag | What it adds |
| --- | --- |
| `--tag vX.Y.Z` | override the release that supplied the installer |
| `--cli` | on a Mac: only the `ftll` binary, for a headless Mac |
| `--up` | `ftll service install --role up`: the construct and this machine's satellite, from login |
| `--commander` | `ftll service install --role commander` |
| `--listen lan` | let other machines connect to `--up` or `--commander` on the LAN |
| `--satellite LINK` | `ftll join LINK`, then `ftll service install --role satellite` |
| `--no-service` | prints the service command instead of running it |
| `--prefix DIR` | where FTLL.app (or, with `--cli` and on Linux, `ftll`) goes |
| `--from DIR` | installs from assets in DIR instead of downloading them |

A service is a launchd agent on macOS or a systemd user unit on Linux.

`releases/latest` selects the latest stable release. For a nightly, use the
installer URL on its release page. For older installers, also pass the
same tag with `--tag`. To run a Construct your other Macs can reach, pass
`--up --listen lan` to an installer that supports `--listen`.

**A client Mac** (a MacBook that uses a construct elsewhere) takes the app only. Open FTLL, choose
"Connect to my construct", and paste a link from `ftll pair --role client` on the construct. See
[HEADLESS.md](HEADLESS.md) for constructs and satellites without a screen.

**Machines that run threads** need OpenCode 2.4.6 on `PATH`
(`npm install --global @opencode/cli@2.4.6`).

**The macOS app** is ad-hoc signed and not notarized. `install.sh` installs it without
Gatekeeper's quarantine; a browser download of the zip would be blocked.

**To remove FTLL:** `ftll service uninstall`, `ftll path uninstall`, then delete FTLL.app or
`~/.local/bin/ftll`. Data lives in `~/.ftll`.

Cutting a release: [RELEASING.md](../RELEASING.md).
