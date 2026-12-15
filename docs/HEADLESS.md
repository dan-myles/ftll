# Headless machines

The usual commander and satellites are always-on machines with no app: a Mac mini, a Linux box, a
build host. Each runs the one `ftll` binary and is set up from a terminal. The MacBook you work
on is a client: it runs only the app (COMMANDER.md §1.6). Satellites are macOS and Linux only.

`scripts/e2e/headless.sh` runs this whole page on one Mac, each machine in its own throwaway home,
with a real turn on a real model.

## The commander

```sh
ftll commander --listen lan
ftll service install --role commander -- --listen lan
```

`--listen lan` lets other machines on the network reach it, and turns on its LAN announcement, so
a Mac with the app lists it under "On this network". Without it the commander listens on loopback
only, and other machines reach it with a pairing link through its relay.

`ftll service install` makes it a per-user service that starts at login and comes back when it
stops: a launchd agent on macOS (`~/Library/LaunchAgents/dev.ftll.commander.plist`), a systemd
user unit on Linux. It needs no root and installs nothing else. Everything after `--` is passed
to the role. `ftll service status`, `ftll service logs -f` and `ftll service uninstall` manage
it. A commander runs no agent of its own; threads run on satellites.

## A satellite

On the commander:

```sh
ftll pair --role satellite
```

It prints a one-time link (15 minutes) and its QR code. On the satellite, with OpenCode on `PATH`:

```sh
ftll join 'ftll://…' --name forge
ftll satellite
ftll service install --role satellite
```

`ftll join` pairs the machine and keeps its token in the keychain (a file only you can read where
there is none). `ftll satellite`, with no `--name`, runs as the machine it joined as. It starts
`opencode serve` and links to the commander, which lists it on its Machines screen.

## The client

On the commander, `ftll pair --role client` prints a link and QR code for the app. On the MacBook,
the app's first screen asks what the Mac is for. Choose "Connect to my commander", then either:

- pick the commander under "On this network" and approve the Mac on the commander's Machines
  screen once both show the same six words, or
- paste the link.

The client starts no `ftll up`, no OpenCode and no service, and listens on no port. It keeps
`role.json` and `commander.json` in `~/.ftll/client`, with its token and key in the keychain.
