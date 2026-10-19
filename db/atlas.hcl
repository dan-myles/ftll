# Each environment is named after the task that uses it. In every block, `dev`
# is Atlas's own term for a disposable scratch database it plans against; it is
# never a development branch.

# task db:diff: compare schema.sql with the committed migrations and write the
# next migration file. No target database.
env "diff" {
  src = "file://schema.sql"
  dev = "docker://postgres/17/dev?search_path=public"

  migration {
    dir              = "file://migrations"
    revisions_schema = "atlas_schema_revisions"
  }
}

# The backend stack's PushSchema Action: make a development stage's branch in
# DATABASE_URL match schema.sql declaratively. No migration file is written.
env "push" {
  src = "file://schema.sql"
  url = urlqueryset(getenv("DATABASE_URL"), "search_path", "public")
  dev = "docker://postgres/17/dev?search_path=public"
}

# The backend stack's ApplyMigrations Action, and task db:migrate for repair:
# apply the committed migrations to the staging or production branch in
# DATABASE_URL.
env "migrate" {
  url = urlqueryset(getenv("DATABASE_URL"), "search_path", "public")

  migration {
    dir              = "file://migrations"
    revisions_schema = "atlas_schema_revisions"
  }
}
