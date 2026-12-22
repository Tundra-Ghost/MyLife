# Decisions

Defaults the builder picked where the spec left a gap (build rule 5).
Tanner can change any of these. Newest at the bottom.

| # | Date | Topic | Decision | Why |
| --- | --- | --- | --- | --- |
| 1 | 2026-10-06 | Phase 1 split | Phase 1 ships in steps. Step 1: scaffold, encrypted database, tasks, Today, quick capture, scheduler logic. Step 2: calendar and Google sync. Step 3: tray agent loop, reminders, snooze. Step 4: backups, restore, daily brief, evening shutdown. | Keeps each PR small enough to review. |
| 2 | 2026-10-06 | SQLCipher build | `rusqlite` uses `bundled-sqlcipher-vendored-openssl`, the same as `bundled-sqlcipher` but it also builds OpenSSL. | No separate OpenSSL install on Windows. |
| 3 | 2026-10-06 | App password | Minimum 8 characters. SQLCipher derives the key from it (PBKDF2-HMAC-SHA512, SQLCipher 4 defaults). | The spec does not give a length. |
| 4 | 2026-10-06 | Top 3 order | Active tasks sorted by due date (soonest first), then undated, then oldest first. Catch-up tasks are left out. | The spec does not say how to pick the top 3. A manual "pin to top 3" can come with the evening shutdown. |
| 5 | 2026-10-06 | Catch-up | A task is in Catch-up when its due date is before today in Anchorage time. "Today" moves it to today with no penalty. | Spec: missed tasks move to Catch-up, not a red list. |
| 6 | 2026-10-06 | Steps | Steps are tasks linked to their parent in `links` with relation `step_of`. Steps can't have steps. | Uses the spec's `links` table. One level keeps it simple. |
| 7 | 2026-10-06 | Quick capture | Saves to the Inbox as a task. Module keywords (chores, gym, finance) are stored as `suggested_module` and used once those modules exist. | Phase 2 modules are not built yet. |
| 8 | 2026-10-06 | Quick capture window | The hotkey shows the main window and opens a capture box in it. | Simpler than a second window. Can split out later. |
| 9 | 2026-10-06 | Date-only fire time | Offset triggers with only a date fire at 9 AM local. | The spec gives no time of day. |
| 10 | 2026-10-06 | Ladder level 4 | Capped at level 3 until phone push ships in Phase 4. | Spec: ntfy is Phase 4. |
| 11 | 2026-10-06 | Tray agent | The agent runs inside the app process, in the tray. Closing the window hides it. | One process is simpler to install and update. Can split later if needed. |
| 12 | 2026-10-06 | In-app shortcuts | Alt+1 Today, Alt+2 Tasks, Ctrl+N quick capture. | Spec: keyboard shortcuts for everything. |
| 13 | 2026-10-06 | Schema | `migrations/0001_init.sql` is the spec schema, copied as-is. | Spec: follow the schema exactly. |
| 14 | 2026-10-06 | Installing and updating | Every merge to `main` builds an MSI and publishes it as a GitHub Release (`.github/workflows/release.yml`). Version is `0.1.<build number>`. A fixed WiX upgrade code makes each MSI upgrade the last one. | Tanner wants to install and update as work lands. Uses only Tauri's built-in bundler. |
| 15 | 2026-10-06 | In-app auto-update | Not built. It needs the Tauri updater plugin, which is not on the approved library list. Waiting on Tanner. | Spec build rule 7: no libraries outside the list without approval. |
| 16 | 2026-10-06 | Calendar time zone | Calendar grids use the PC's time zone, which is Anchorage on Tanner's PC. Stored times stay UTC. | Simplest correct option for a single-user Windows app. |
| 17 | 2026-10-06 | Week start | Weeks start on Sunday. | US default. Easy to change later. |
| 18 | 2026-10-06 | Time-blocking | Drag a task onto the calendar, or click the task and then click a time. Blocks use the task's estimate, or 30 minutes. Dropping on a month day blocks 9 AM. | Click-to-place also works with no mouse drag. |
| 19 | 2026-10-06 | Editing repeating events | Edits and deletes apply to every occurrence. Single-occurrence edits can come later. | Keeps step 2 small. |
| 20 | 2026-10-06 | Event delete | Soft delete through a new `archived_at` column on `events` (migration 0002). | Spec hard rule: deletes are soft. |
| 21 | 2026-10-06 | Agent after restart | MyLife starts at Windows login (installed builds only) and sits in the tray. Reminders run once the app password is entered. Windows Hello unlock (spec, optional) will remove that step later. | The database is encrypted with the app password, so the agent can't read it before unlock. |
| 22 | 2026-10-06 | Snooze times | Later today = 3 hours. Tomorrow = 9 AM. This weekend = Saturday 9 AM (next Saturday if it's already the weekend). When I'm free = next open 30 minutes on the calendar, 9 AM to 9 PM, within 7 days. | The spec names the options but not the times. |
| 23 | 2026-10-06 | Due-date reminders | Starter rule "Task due today" reminds at 9 AM on the due date. Tasks with an exact time remind at that time instead. No reminder is made for a time before the task existed. | Avoids double and stale alerts. |
| 24 | 2026-10-06 | Reminder Done | Done on a reminder closes the reminder only. Finishing a task closes its reminders. | Keeps "I saw it" separate from "I did it". |
| 25 | 2026-10-06 | Rules in Phase 1 | Runs `time` and `offset` (task due date) triggers, and `notify` and `create_task` actions. Other types are saved but run when their modules ship. | Matches the Phase 1 gate. |
| 26 | 2026-10-06 | Snooze check-in | After 5 snoozes the reminder asks: too big, wrong time, or not needed. | Spec. |
| 27 | 2026-10-06 | Backups | Daily backup on the first agent pass each day, to the folder picked in Settings (default: the app's `backups` folder). Keeps the last 30 daily backups. Manual and safety backups are never pruned. | Spec asks for daily backups to a chosen folder. |
| 28 | 2026-10-06 | Restore | Restore asks for the app password, checks the backup opens, backs up the current data, then swaps. An older backup is upgraded by the normal migrations. | Spec build rule 6. |
| 29 | 2026-10-06 | Daily brief contents | Phase 1 brief shows today's calendar, due count, reminders, Catch-up, then asks for the one must-do. Weather, bills, and goal steps join when those modules ship. | Those modules are later phases. |
| 30 | 2026-10-06 | Brief and shutdown timing | "Start your day" shows on Today until done or skipped, before 5 PM. "Shut down for the day" shows after 5 PM. Both are always in the Top 3 header. | Spec gives no times. |
| 31 | 2026-10-06 | Top 3 pins | The must-do and last night's top 3 picks lead the Top 3. The rest fill from due dates. | Closes the gap in decision 4. |
| 32 | 2026-12-22 | Google sign-in | You make a free "Desktop app" OAuth client in Google Cloud and paste its ID and secret into Settings. Sign-in uses the browser, a one-time local address, and PKCE. The refresh token and client secret live in Windows Credential Manager. | Google needs a client per app. A shared client would put a secret in the installer. |
| 33 | 2026-12-22 | Calendar sync limits | Main (primary) Google calendar only. Syncs every 5 minutes and on "Sync now". First sync reads 60 days back. Local one-off events older than 30 days are not sent. If an event changed on both sides, the MyLife copy wins. A change to one occurrence of a repeating Google event is skipped; the series stays. Times are read in Anchorage time. | Keeps sync simple and safe. Matches decision 19 (repeat edits apply to all). |
| 34 | 2026-12-22 | Extra hash crates | RustCrypto `sha2` (file checks, Google PKCE) and `sha1` (only for the Pwned Passwords check, which needs it). Neither protects secrets. Vault crypto stays Argon2id and XChaCha20-Poly1305. | The spec picks PKCE-style sign-in and Pwned Passwords, which need these hashes. |
| 35 | 2026-12-22 | Merging | Claude merges each finished module to `main` once Windows CI is green, so a new MSI ships each time. | Tanner chose this on 2026-12-22. |
| 36 | 2026-12-22 | Chore periods | Daily chores reset each day, weekly ones each Sunday, monthly ones on the 1st. A weekly chore can have a set day and a monthly one a set date (1 to 28); it shows from then. A chore is done or not for its period, so missed ones never stack. | Spec: "Missed daily chores reset the next day instead of stacking up." |
| 37 | 2026-12-22 | 10-minute reset | Picks due chores that fit in 10 minutes: daily first, then the ones waiting longest. A chore with no estimate counts as 5 minutes. | The spec doesn't say how to pick. |
| 38 | 2026-12-22 | Zone of the week | Zones rotate A to Z, changing each Sunday. Chores marked "deep clean" only show in their zone's week. | Spec: one area gets a deeper clean each week, on rotation. |
| 39 | 2026-12-22 | Timers and trash night | Washer 45 min, dryer 60, dishwasher 120 (custom timers too). Timers ring even in quiet hours because you started them. Trash night reminds at 7 PM the night before pickup. | The spec gives no times. |
| 40 | 2026-12-22 | XP | Task 10 XP, chore 5 XP. 100 XP per level. Undo takes the XP back. Rewards can be turned off in Settings. | Spec: XP and streaks, on by default with a setting to turn off. |
| 41 | 2026-12-22 | Starter chores | "Add starter chores" adds a common list of 18 chores across 6 zones. Nothing is added until you click it. | Tanner has no chore list yet. |
| 42 | 2026-12-22 | Exercise library | A bundled list of about 50 exercises with how-to text and muscles, written for MyLife (`src/modules/gym/exercises.json`). Each has a movement pattern and the equipment it needs. A wger import can come later. | Works offline with no account. wger noted in IDEAS. |
| 43 | 2026-12-22 | Gym profiles | Planet Fitness: benches, dumbbells, Smith machine, machines, cables (no barbells or racks). Local gym: everything. Both are editable, and more gyms can be added. | Spec gym profiles. |
| 44 | 2026-12-22 | Routine builder | 2 or 3 days: full body A/B. 4 days: upper/lower. 5+: upper/lower/full. Reps: strength 5, muscle or general 10, fat loss 12. Sets: new 2, some 3, a lot 4. 30 min = 4 exercises, 45 = 5, 60 = 6. Default days Mon/Wed/Fri at 5:30 PM, 10 min drive. | Spec asks for a beginner plan such as 3-day full body. |
| 45 | 2026-12-22 | Auto progression | If every planned set at last time's top weight hit its reps, add 10 lb (lower body on barbell, Smith, or machine) or 5 lb (upper body and all dumbbells). Otherwise keep the weight. Bodyweight moves have no weight. | Spec: raise the weight when you hit all your reps. |
| 46 | 2026-12-22 | Gym streak | Counts gym days in a row with any workout (full, 10-minute, or Phase 0 "I went"). Extra visits on rest days add to it. Today never breaks it before it's over. | Spec: minimum workouts keep the streak. |
| 47 | 2026-12-22 | Gym alerts | "Leave for the gym" at start time minus 15 minutes minus drive time. Bag check at 8 PM the night before. Both are rules you can switch off on the Reminders screen. | Spec gives no times. |
| 48 | 2026-12-22 | Deleting a logged set | Tapping a logged set removes it with no backup. | It's a single number you just typed and can re-enter. |
