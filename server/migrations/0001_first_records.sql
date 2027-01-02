-- The records behind LWBench's first screens. A migration that has been
-- merged is never edited: a later change is a new file.

CREATE TABLE lab (
    id uuid PRIMARY KEY,
    name text NOT NULL CHECK (name <> ''),
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX lab_name ON lab (lower(name));

CREATE TABLE person (
    id uuid PRIMARY KEY,
    name text NOT NULL CHECK (name <> ''),
    email text NOT NULL CHECK (email <> ''),
    password_hash text NOT NULL,
    administrator boolean NOT NULL DEFAULT false,
    -- A person who leaves is switched off, never deleted: the history still
    -- names them.
    active boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX person_email ON person (lower(email));

-- What each person is in each lab.
CREATE TABLE lab_person (
    lab_id uuid NOT NULL REFERENCES lab,
    person_id uuid NOT NULL REFERENCES person,
    role text NOT NULL CHECK (role IN ('lab_manager', 'member')),
    PRIMARY KEY (lab_id, person_id)
);

CREATE TABLE device (
    -- The permanent ID on the label, such as WB-7K3M-Q2XA.
    code text PRIMARY KEY CHECK (code ~ '^WB-[1-9A-HJKMNP-TV-Z]{4}-[1-9A-HJKMNP-TV-Z]{4}$'),
    lab_id uuid NOT NULL REFERENCES lab,
    kind text NOT NULL CHECK (kind IN ('logger', 'particle_monitor', 'co_monitor', 'filter_sampler', 'other')),
    name text NOT NULL CHECK (name <> ''),
    maker text NOT NULL DEFAULT '',
    model text NOT NULL DEFAULT '',
    serial text NOT NULL DEFAULT '',
    registered_at timestamptz NOT NULL DEFAULT now(),
    registered_by uuid NOT NULL REFERENCES person,
    -- Goes up by one at every edit, so that two people editing at once are
    -- told, instead of the second undoing the first.
    version integer NOT NULL DEFAULT 1
);
-- Two devices of one lab with one name could not be told apart on a shelf.
CREATE UNIQUE INDEX device_name ON device (lab_id, lower(name));
-- The same maker, model and serial number is the same device.
CREATE UNIQUE INDEX device_serial ON device (lower(maker), lower(model), lower(serial)) WHERE serial <> '';

-- Every change to a record: who, when, why, and what it was before and after.
CREATE TABLE change (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at timestamptz NOT NULL DEFAULT now(),
    -- Empty when the change was made with a command on the server itself.
    person_id uuid REFERENCES person,
    record_kind text NOT NULL,
    record_id text NOT NULL,
    why text NOT NULL DEFAULT '',
    before jsonb,
    after jsonb
);
CREATE INDEX change_record ON change (record_kind, record_id, id);

-- Nothing overwrites the history, and no permanent ID changes or is freed for
-- another device.
CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION '% on % is not allowed', TG_OP, TG_TABLE_NAME;
END
$$;
CREATE TRIGGER change_is_kept BEFORE UPDATE OR DELETE ON change
    FOR EACH ROW EXECUTE FUNCTION refuse();
CREATE TRIGGER change_is_not_emptied BEFORE TRUNCATE ON change
    FOR EACH STATEMENT EXECUTE FUNCTION refuse();
CREATE TRIGGER device_is_kept BEFORE DELETE ON device
    FOR EACH ROW EXECUTE FUNCTION refuse();
CREATE TRIGGER device_code_is_kept BEFORE UPDATE OF code ON device
    FOR EACH ROW WHEN (OLD.code <> NEW.code) EXECUTE FUNCTION refuse();
