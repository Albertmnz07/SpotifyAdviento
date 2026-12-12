# Triage Labels

The skills speak in terms of five canonical triage roles. This file maps those roles to the actual label strings used in this repo's issue tracker.

| Label in mattpocock/skills | Label in our tracker | Meaning                                  |
| -------------------------- | -------------------- | ---------------------------------------- |
| `needs-triage`             | `needs-triage`       | Maintainer needs to evaluate this issue  |
| `needs-info`               | `needs-info`         | Waiting on reporter for more information |
| `ready-for-agent`          | `ready-for-agent`    | Fully specified, ready for an AFK agent  |
| `ready-for-human`          | `ready-for-human`    | Requires human implementation            |
| `wontfix`                  | `wontfix`            | Will not be actioned                     |

When a skill mentions a role (e.g. "apply the AFK-ready triage label"), use the corresponding label string from this table.

Edit the "Label in our tracker" column to match whatever vocabulary you actually use.

## Model complexity labels

Every implementation issue in this repository carries **exactly one** model complexity label indicating the tier of model needed to implement it:

| Label          | Complexity criteria                                                                                                                                      |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `model:low`    | Initial scaffolding, configuration (`mise.toml`, Docker, hooks), simple SQL migrations, static HTML/CSS layout, or mechanical tests.                     |
| `model:medium` | Domain/application use cases in Rust, HTTP endpoints with JSON Schema contract validation + TS generation, Spotify API/Embed integration, or frontend state logic. |
| `model:high`   | Reserved strictly for delicate concurrency, complex algorithms, or critical cross-layer coupling.                                                        |

**Rule:** Whenever `/to-tickets` is run or any new implementation issue is created, assign **exactly one** of `model:low`, `model:medium`, or `model:high` according to the criteria above.
