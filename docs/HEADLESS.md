# Headless machines

The usual construct and satellites are always-on machines with no app: a Mac mini, a Linux box, a
build host. Each runs the one `ftll` binary and is set up from a terminal. The MacBook you work
on is a client: it runs only the app. Satellites are macOS and Linux only.

## The construct

```sh
ftll construct --listen lan
ftll service install --role commander -- --listen lan
```

`--listen lan` lets other machines on the network reach it, and turns on its LAN announcement, so
a Mac with the app lists it under "On this network". Without it the construct listens on loopback
only, and other machines reach it with a pairing link through its relay.

`ftll service install` makes it a per-user service that starts at login and comes back when it
stops: a launchd agent on macOS (`~/Library/LaunchAgents/dev.ftll.commander.plist`), a systemd
user unit on Linux. It needs no root and installs nothing else. Everything after `--` is passed
to the role. `ftll service status`, `ftll service logs -f` and `ftll service uninstall` manage
it. A construct runs no agent of its own; threads run on satellites.

## A satellite

A satellite runs threads, builds and simulators for the construct, in any mix. Say which when you
make its pairing link on the construct:

```sh
ftll pair --role satellite --as thread-satellite   # runs threads
ftll pair --role satellite --as build-machine      # builds, simulators and devices, no threads
ftll pair --role satellite --roles threads,builds  # any mix: threads, builds, devices, 3d
```

The construct keeps the roles with the link and gives them to the machine when it joins, so a
build machine is never offered a thread. `ftll join` can narrow them with its own `--as` or
`--roles`, never widen them. Without either, a satellite runs threads.

The link works once, for 15 minutes, and comes with its QR code. On the satellite, with OpenCode
on `PATH` when it runs threads:

```sh
ftll join 'ftll://…' --name forge
ftll satellite
ftll service install --role satellite
```

`ftll join` pairs the machine and keeps its token in the keychain (a file only you can read where
there is none). `ftll satellite`, with no `--name`, runs as the machine it joined as. It starts
`opencode serve` and links to the construct, which lists it on its Machines screen.

## The client

On the construct, `ftll pair --role client` prints a link and QR code for the app. On the MacBook,
the app's first screen asks what the Mac is for. Choose "Connect to my construct", then either:

- pick the construct under "On this network" and approve the Mac on the construct's Machines
  screen once both show the same six words, or
- paste the link.

The client starts no `ftll up`, no OpenCode and no service, and listens on no port. It keeps
`role.json` and `commander.json` in `~/.ftll/client`, with its token and key in the keychain.

## Mac login sessions

Run `ftll service status` to see the launchd domain. A launch agent defaults
to Aqua. Bootstrapping it in the user domain before login can fail with
error 5 unless its session type is Background. FTLL marks that fallback
only when no desktop is available. A later managed restart with a desktop
returns the marked job to Aqua. It preserves a Background choice you made
yourself. Do not bootstrap a second copy in a different domain.

For a machine with multiple installations, specify `--label` on local
service updates. FTLL refuses to guess when more than one service exists.
