# ftll command

Build with `BLOOD_JOBS=3 blood build ftll.cli.main -o /tmp/ftll`.
Use a throwaway HOME and FTLL_DATA_DIR with FTLL_KEYCHAIN=file.

- main.rs — main.blood starts construct and satellite. Use --no-opencode
  for satellite. subjects.blood registers the construct migrations and routes.
  Extension handlers are unavailable in this first build.
- up.rs, trust.rs, service/, update.rs, doctor/ and all other CLI commands
  are missing. Do not install this build over an existing service.
