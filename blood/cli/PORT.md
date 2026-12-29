# ftll command

Build with `BLOOD_JOBS=3 blood build ftll.cli.main --dev -o /tmp/ftll`.
Use a throwaway HOME and FTLL_DATA_DIR with FTLL_KEYCHAIN=file.

- main.rs — main.blood starts construct (alias commander), satellite,
  up and update-watch. Use --no-opencode for satellite and up.
  subjects.blood registers the construct migrations and routes. Extension
  handlers are unavailable in this build.
- up.rs — up.blood starts both roles in one process. The bound port passes
  from the construct to its satellite, including --port 0. Missing service
  ownership, log rotation, doctor, backend supervision and update hooks.
- trust.rs — rpc.blood, trust.blood and join.blood issue and redeem coded
  satellite and client links over TCP/TLS and iroh. Missing QR output,
  approval without a code, fleet roles, agents, devices and machines.
  Some output and error strings still differ.
- service/, update.rs, doctor/ and other commands are missing.
  Do not install this build over an existing service.
