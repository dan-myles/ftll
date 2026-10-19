CREATE TABLE users (
  -- Schema
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workos_user_id text NOT NULL,
  username text,
  primary_email_address text NOT NULL,
  primary_email_address_verified boolean NOT NULL DEFAULT false,
  first_name text,
  last_name text,
  full_name text,
  initials text NOT NULL,
  profile_picture_url text,
  locale text,
  last_sign_in_at timestamptz,
  deleted_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),

  -- Constraints
  CONSTRAINT users_primary_email_address_lower
    CHECK (primary_email_address = lower(primary_email_address))
);

CREATE UNIQUE INDEX users_username_key
  ON users (username)
  WHERE username IS NOT NULL;

CREATE UNIQUE INDEX users_workos_user_id_key
  ON users (workos_user_id);

-- Deleted users hold no email: a returning sign-up restores the latest of them.
CREATE UNIQUE INDEX users_primary_email_address_key
  ON users (primary_email_address)
  WHERE deleted_at IS NULL;
