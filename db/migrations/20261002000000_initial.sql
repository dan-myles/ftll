-- Create "users" table
CREATE TABLE "users" (
  "id" uuid NOT NULL DEFAULT gen_random_uuid(),
  "workos_user_id" text NOT NULL,
  "username" text NULL,
  "primary_email_address" text NOT NULL,
  "primary_email_address_verified" boolean NOT NULL DEFAULT false,
  "first_name" text NULL,
  "last_name" text NULL,
  "full_name" text NULL,
  "initials" text NOT NULL,
  "profile_picture_url" text NULL,
  "locale" text NULL,
  "last_sign_in_at" timestamptz NULL,
  "deleted_at" timestamptz NULL,
  "created_at" timestamptz NOT NULL DEFAULT now(),
  "updated_at" timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY ("id"),
  CONSTRAINT "users_primary_email_address_lower" CHECK (primary_email_address = lower(primary_email_address))
);
-- Create index "users_username_key" to table: "users"
CREATE UNIQUE INDEX "users_username_key" ON "users" ("username") WHERE (username IS NOT NULL);
-- Create index "users_workos_user_id_key" to table: "users"
CREATE UNIQUE INDEX "users_workos_user_id_key" ON "users" ("workos_user_id");
-- Create index "users_primary_email_address_key" to table: "users"
CREATE UNIQUE INDEX "users_primary_email_address_key" ON "users" ("primary_email_address") WHERE (deleted_at IS NULL);
