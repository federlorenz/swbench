-- What each device was calibrated for, from when, and for how long. A new
-- calibration stands beside the one before it and replaces it from its day on.

CREATE TABLE calibration (
    id uuid PRIMARY KEY,
    device_code text NOT NULL REFERENCES device,
    corrects text NOT NULL CHECK (corrects IN
        ('pm1', 'pm2_5', 'pm10', 'co', 'co2', 'no2', 'temperature', 'humidity', 'flow_rate')),
    -- A corrected reading is the reading times the factor, plus the offset.
    -- Numeric keeps them as they were typed: 0.90 stays 0.90.
    factor numeric NOT NULL CHECK (factor > 0),
    "offset" numeric NOT NULL DEFAULT 0,
    -- Days of the lab that owns the device.
    valid_from date NOT NULL,
    -- How long it lasts. With neither, until the next one.
    lasts_days integer CHECK (lasts_days > 0),
    lasts_months integer CHECK (lasts_months > 0),
    CHECK (lasts_days IS NULL OR lasts_months IS NULL),
    ended_early date CHECK (ended_early >= valid_from),
    ended_why text NOT NULL DEFAULT '',
    -- Off for one that was entered by mistake.
    counts boolean NOT NULL DEFAULT true,
    method text NOT NULL DEFAULT '',
    done_by text NOT NULL DEFAULT '',
    version integer NOT NULL DEFAULT 1
);
CREATE INDEX calibration_device ON calibration (device_code);
-- With two from the same day, nobody could tell which one counts.
CREATE UNIQUE INDEX calibration_day ON calibration (device_code, corrects, valid_from) WHERE counts;

CREATE TABLE certificate (
    id uuid PRIMARY KEY,
    calibration_id uuid NOT NULL REFERENCES calibration,
    name text NOT NULL CHECK (name <> ''),
    media_type text NOT NULL,
    bytes bytea NOT NULL,
    added_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX certificate_calibration ON certificate (calibration_id);

CREATE TRIGGER calibration_is_kept BEFORE DELETE ON calibration
    FOR EACH ROW EXECUTE FUNCTION refuse();
CREATE TRIGGER calibration_keeps_its_device BEFORE UPDATE OF device_code ON calibration
    FOR EACH ROW WHEN (OLD.device_code <> NEW.device_code) EXECUTE FUNCTION refuse();
CREATE TRIGGER certificate_is_kept BEFORE UPDATE OR DELETE ON certificate
    FOR EACH ROW EXECUTE FUNCTION refuse();
