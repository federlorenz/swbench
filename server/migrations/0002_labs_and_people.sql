-- What the Setup page needs: a lab's country and time zone, and accounts whose
-- owners choose their own password through a link that works once.

ALTER TABLE lab
    ADD COLUMN country text NOT NULL DEFAULT '',
    -- An IANA name, such as Africa/Nairobi.
    ADD COLUMN time_zone text NOT NULL DEFAULT '',
    ADD COLUMN version integer NOT NULL DEFAULT 1;

ALTER TABLE person
    -- Empty until the person has opened their first link.
    ALTER COLUMN password_hash DROP NOT NULL,
    ADD COLUMN version integer NOT NULL DEFAULT 1;

-- The one link, at most, with which a person can choose a password. Only a
-- fingerprint of it is kept, so a copy of the database opens no account.
CREATE TABLE sign_in_link (
    person_id uuid PRIMARY KEY REFERENCES person,
    fingerprint bytea NOT NULL UNIQUE,
    made_by uuid NOT NULL REFERENCES person,
    expires_at timestamptz NOT NULL
);
