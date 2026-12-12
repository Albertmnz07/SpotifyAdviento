# Spotify Advent

A musical advent calendar web application where a **Creator** pairs a date range of songs from Spotify and shares the result via a **Share Link**.

## Language

**Calendar**:
A personalized musical advent calendar with an optional title (defaulting to "Spotify Advent"), spanning a contiguous date range of 1 to 31 days in any time of year, with a single time zone chosen by the **Creator** that decides when each **Calendar Day** becomes available, composed of one **Calendar Day** per date, each assigned a **Track**. Once published, a **Calendar** is immutable.
_Avoid_: Playlist, Board, Advent

**Calendar Day**:
A single date entry within a **Calendar**, associated with one **Track** and holding a shared state (locked, available, or discovered) visible to every **Visitor**. Its **Track** remains hidden until the **Calendar Day** is discovered.
_Avoid_: Cell, Tile, Box, Slot, Card

**Track**:
A Spotify song assigned to a **Calendar Day**, identified along with its title, artist(s), and cover artwork.
_Avoid_: Song, Audio, Item

**Creator**:
The person who configures a **Calendar**, assigns a **Track** to each **Calendar Day**, and publishes it to generate a **Share Link**.
_Avoid_: Admin, Author, Owner, User

**Share Link**:
A unique, unguessable URL that grants access to a published **Calendar** to anyone who holds it.
_Avoid_: Invite, Token, Access URL
_Boundary note_: Use **Share Link** / `shareLink` in prose, Rust `domain`/`application` types, and frontend state; JSON contracts, database columns, and HTTP route specs retain `share_token` (and `/c/{token}` per Spec `#12`).

**Visitor**:
Anyone who opens a published **Calendar** through its **Share Link** to discover and listen to its **Calendar Days**. Once a **Calendar Day** is discovered by any **Visitor**, it remains discovered for all subsequent **Visitors**.
_Avoid_: Recipient, Guest, Listener, User
