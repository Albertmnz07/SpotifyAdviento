CREATE TABLE tracks (
    spotify_track_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    cover_url TEXT NOT NULL,
    metadata_synced_at TIMESTAMPTZ NOT NULL,
    is_available BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE calendars (
    id UUID PRIMARY KEY,
    share_token TEXT NOT NULL UNIQUE CHECK (char_length(share_token) = 22),
    title TEXT NOT NULL CHECK (char_length(title) BETWEEN 1 AND 80),
    timezone TEXT NOT NULL,
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (end_date >= start_date AND (end_date - start_date) <= 30)
);

CREATE TABLE calendar_days (
    calendar_id UUID NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    day_date DATE NOT NULL,
    spotify_track_id TEXT NOT NULL REFERENCES tracks(spotify_track_id),
    discovered_at TIMESTAMPTZ NULL,
    PRIMARY KEY (calendar_id, day_date)
);
