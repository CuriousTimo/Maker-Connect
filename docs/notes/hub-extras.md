# Hub extras: items 1, 2, 4-8 of the comparison (branch `wip/hub-extras`)

Owner, 2026-12-08, after the comparison with other projects: "kunnen we nu 1,2,4,5,6,7,8 bouwen in een
eigen branch?" All of it is the hub's own UI and data ("Our own choices are allowed only in our UI",
CLAUDE.md §2): nothing new goes to a machine except item 1, which sends what Preheat PLA already sends
with other numbers. SSO is not wanted now ("sso nog niet -> later LDAP misschien").

## Built

- **4, a laser's alarm in words** (`d9b97df`): beside `ALARM:X` on a laser's page, the gnea/grbl wiki's
  row (`Grbl-v1.1-Interface.md:237-246` at `86e8ecd`), word for word, compared by a test. Alarms only, as
  asked; the wiki's `error:X` table is not used.
- **2, one file to several printers** (`8ae3873`). Owner's choice: "Each machine on its own": every chosen
  machine gets the file as by its own Print (the same route and checks); what each did is told, nothing
  is undone. Not for a laser (it loads one job).
- **1, Preheat <material>** (`02dbf03`). Owner's choice: "Loaded spool, bed = min": the spool on the
  printer's tool (`material_tool`), nozzle at its OpenPrintTag `preheat_temp`, bed at `min_bed_temp`,
  each checked as a typed temperature, sent as Preheat PLA's `M104`/`M140`.

- **5, approval** (`3e6475a`), **6, quotas** (`beeabdd`), **7, trainings** (`797e22d`), **8, laser
  materials** (`124a86e`): as below, with these differences from the plan:
  - 6: the week starts Monday 00:00 in the **space's time zone** (the one its opening hours use), not
    the hub's local time.
  - 7: not a page of its own but a **Trainings card on Space → Permissions**, which every member sees.
    Passing keeps a grant the person already holds on the group only if it has at least use and lasts
    at least as long (or has no end); otherwise the training's grant replaces it, nothing is merged.
    Passed is ticked once the training has started, once per person; nobody ticks their own row.
    Everyone sees who signed up and who passed.

## The plan, with the owner's choices

### 5. Approval per file (owner: "Per machine group, Host+")

- A switch per machine group, **Jobs need approval** (`machine_groups.jobs_need_approval`).
- A file put on a machine in such a group by someone below Host goes into its queue as **awaiting
  approval**, also when the machine is free; copies too. Host, Admin and Owner are not held.
- The queue skips an item awaiting approval: the next one that is not may start.
- Host+ **Approve** (it then waits its turn as any other) or **Refuse** with a reason (it stays, with
  "Refused by <name>: <reason>" as its problem, until its owner or staff takes it out).
- Printers only: a laser's job is loaded and started by a person with permission to operate it.

### 6. Quotas (owner: "Hours per week, refuse")

- Per machine group: **hours per week per member** (`machine_groups.hours_per_week`, empty: none).
- Counted: the member's jobs on the group's machines that started this week (Monday 00:00, the hub's
  local time), from start to end, or to now while running. Jobs record who started them by user id
  from now on (`jobs.by_user`); older jobs have none and do not count.
- At the limit: the hub refuses to queue or start a new job for that member on that group's machines and
  says why ("Your 4 h this week on <group> are used up"); a queued one waits with that as its problem; a
  running job is never stopped. Host+ are not counted.

### 7. Training sessions (owner: "Session gives a dated permission")

- A Host+ plans a session: title, machine group, date and time, trainer (a member), places, and how long
  the permission it gives lasts (days).
- Members sign up (up to the places) and may sign off before it starts.
- Afterwards the trainer or a Host+ ticks who passed; each gets the group's "trained" permission as the
  existing "Trained: give it" does (`action_grants`), ending that many days later.
- A page under Space: Trainings, the coming ones and the past ones with who passed.

### 8. Laser materials (owner: "Per material per laser model, shown")

- A new kind in Materials: **laser sheets** (name, thickness mm, note).
- Per sheet, settings per laser model (the machine's profile): operation (cut, engrave, score), power %,
  speed mm/min, passes, note.
- Shown in Materials and on a laser's Control tab (the settings for that laser's profile). Nothing is
  sent to the laser and nothing goes into a design.

## The owner's OK on the details (2026-12-08)

- Items 5-7's details as written above: "OK as written".
- Item 6 on lasers: "Lasers too": Start burn is refused when the member's weekly hours on the laser's
  group are used up.
- Item 8's units: "Power %, speed mm/min" (shown only).
- Item 1 without a profile: "Same cap" (the typed temperatures' 260/100 °C).
