# Changelog

## Phase 3: Reading receipts, and holidays

- Photos and scans linked to any item are read on this PC. Their text shows under the file and search finds it.
- Receipts: "Fill from receipt" fills the store, total, and date from the photo.
- US holidays on the calendar. Turn them off in Settings.

## Phase 3: Email

- Email screen for Gmail. Found: bills, receipts, packages, and bookings pulled from your mail, added with one click.
- Inbox in three piles: Act (makes a task), Waiting on reply (reminds after 3 days), Read later. Plus Archive.
- Newsletters: senders by volume, unsubscribe with the sender's own link, and archive all from a sender.
- New rule trigger: when a bill, receipt, shipping, or booking email arrives.
- Tasks skipped 3 times ask "Too big, wrong time, or not needed?"

## Phase 4: Helpers

- Search everything with Ctrl+K or the Search button. Opens the item it finds. Passwords are never searched.
- Weather from the National Weather Service on Today and in the daily brief. First hard freeze makes a Winterize task. Heavy snow and heat alerts.
- Phone alerts with the free ntfy app. Health and account reminders stay vague on the phone.
- New rule kinds: weather (freeze, snow, heat) and "nothing happened for N days" (like no workouts in 7 days).
- Weekly review: wins, slipped tasks, old tasks, money in and out, the week ahead.
- Old task check: tasks untouched for 30 days ask "Keep or archive?" in the weekly review.
- Focus mode: a full-screen timer with breaks, brown noise, and a check-in after a long stretch. Time counts toward the task.
- Optional local AI (Ollama): "Break it down" on tasks, rules from plain English, and a short weekly note.
- Light theme in Settings.

## Phase 3: Passwords and pets

- Passwords: a separate vault file with its own master password and a printable recovery key. Each login is encrypted on its own.
- Import from Chrome, Google, or Firefox CSV. The CSV can be wiped and deleted after.
- Show and copy logins. Copies clear from the clipboard after 30 seconds. After 2 minutes open, showing asks for the master password again.
- Locks after 5 minutes idle, when the app locks, and after the PC sleeps.
- Password check: weak, reused, and leaked (only 5 characters of a hash leave your PC). Makes "Change password" tasks, most important accounts first.
- Accounts section: site, email used, importance, 2FA, recovery info. Flags for 2FA off, old passwords, and accounts unused for 2+ years.
- Password generator.
- Pets: shots, license, checkups, food, meds, vet visits, and pet upkeep jobs (flea and tick, heartworm, nails, litter, reorder food).
- Meals is now "Groceries and meals".

## Phase 3: Life sections

- New Life group in the sidebar: Home, Vehicles, Health, People, Documents, Rentals, Receipts, Preparedness, Career, Meals, Digital life, Journal, Goals, Travel. Each one is a list of things with their own fields, and any section can be hidden.
- Life overview: one tile per section with a calm line like "1 item due soon", plus everything due across your life.
- Upkeep jobs on anything: every so many days, every so many miles or hours, both (whichever comes first), once a year on a date, or one time. "Done" logs it, with an optional date, cost, reading, and note. Done from the reminder list counts too.
- Reminder library with the spec's ready-made jobs: home, Alaska seasonal (studded tires, PFD, block heater, spigots), vehicle, safety, money, life admin, odd but useful, digital. Law-based dates show their source and ask you to confirm them each year.
- Dates in fields remind on their own: registration, insurance, warranties, ID expiry (passport 9 months out), certifications, domains, points expiry, lease end, trips, flight check-in 24 hours before.
- Vehicles: mileage log, service history with costs, fuel log with MPG, VIN lookup and recall check from NHTSA (free, only on a button press).
- Health (private): med dose reminders that keep their time, pill counts that count down, a "Request refill" task under 7 days, and a daily check-in that links energy to sleep.
- People: birthdays 2 weeks out with a gift task at 10 days, and "you haven't talked to X in N days" nudges.
- Meals: shopping list, pantry counts that add low items to the list, recipes, and a week meal plan that builds the list.
- Rentals: rent ledger per tenant, reminders 1 and 3 days late, a polite late notice draft you review and send yourself, turnover checklist 45 days before lease end, and rent received by year.
- Receipts: return-by and warranty end worked out from the purchase date.
- Goals and habits: daily habit checks with streaks. Career: study minutes and streaks per skill.
- Travel: away mode pauses chores and gym and holds home jobs until you're back.
- Checklists on any item, from ready lists (winterize, spring, turnover, move-in, packing, Alaska winter trip, go bag, outage). Link files (scans, manuals, receipts) to any item; the file stays where it is.

## Phase 2, module 3: Money

- Money screen with tabs: Overview, Bills, Spending, Debt-free, Subscriptions, Goals and wish list, Rental.
- Safe-to-spend on Today and in Money: checking minus bills before payday, savings, and a $100 buffer. "Tight. Hold spending." when it's below zero. "Show the math" lists every line.
- Accounts by hand: checking, savings, cards, loans, mortgage. Update a balance in 10 seconds. Balance history is kept.
- Bills on the calendar with a reminder 5 days out and one-tap "Mark paid". Autopay bills mark themselves paid.
- Card and loan payments show up as bills with this month's plan amount.
- Debt-free tracker: your debt-free month, avalanche vs snowball vs your own order, what-if slider, windfall planner (like the PFD), payment plan, promo rate watch (60 and 30 days), card use over 30%, setback alerts, and a paid-off progress bar.
- Payoff math checked against a separate spreadsheet model (`scripts/payoff_check.py`, `docs/money/payoff-check.csv`).
- CSV import from any bank with a preview and column picker. No duplicates on re-import.
- Tags, auto-tag rules ("Always"), the 10-minute money check (untagged list), and monthly budgets.
- Subscription hunter: finds repeat charges, flags price hikes, reminds before renewals.
- Savings goals and the 72-hour wish list ("Still want it?").
- Rental money kept apart, with a CSV export for taxes.
- Net worth trend.
- Plaid bank links with your own free keys: connect in the browser, balances and transactions sync every 5 minutes, Reconnect when a bank asks, Disconnect keeps all history.

## Phase 2, module 2: Gym

- Routine builder: 5 questions, then a beginner plan (for example, 3-day full body).
- Two gym profiles: Planet Fitness and your local gym. Exercises swap to fit each gym, like Smith machine squats at Planet Fitness.
- Exercise library with a short how-to and the muscles each move works.
- Phase 0: for the first 2 weeks, just show up. "I went" counts.
- Fast workout log: last session's numbers next to each exercise, one tap logs a set.
- Auto progression: hit all your reps and the weight goes up next time.
- 10-minute version of every workout. It keeps the streak.
- Gym blocks on the calendar, a "leave in 15 minutes" alert, and a bag check the night before.
- After 2 missed gym days, a no-guilt "what got in the way?" and an easy way to change days.
- 4-week check-in. Swap any exercise in the plan.
- Charts for visits per week and lift numbers.

## Phase 2, module 1: Chores

- Chores screen (Alt+4): daily, weekly, and monthly chores by room or zone.
- "To do now" list. Missed chores reset for the new day, week, or month instead of piling up.
- 10-minute reset: picks chores that fit 10 minutes and runs a countdown.
- Chore roulette picks one for you.
- Zone of the week: one area gets a deeper clean each week, on rotation.
- Timers for the washer, dryer, dishwasher, or anything. They ring until you tap Done.
- Trash night reminder the evening before pickup.
- Printable shared chore chart for renters.
- One-click starter chore list.
- XP for finished tasks and chores (rewards).
- Today shows how many chores are left.
- Migration 0005: XP log, timer reminders.

## Phase 1, step 5: Google Calendar sync

- Two-way sync with your main Google calendar, every 5 minutes. "Sync now" in Settings.
- One-time setup in Settings: paste a Google "Desktop app" login key, then Connect.
- Logins and keys live in Windows Credential Manager, never in MyLife's files.
- If an event changed in both places, the MyLife copy wins.
- Migration 0004: events remember when they last matched Google.

## Phase 1, step 4: Backups and daily flows

- Daily encrypted backup to a folder you pick. Settings screen lists backups.
- Restore from any backup. Asks for the app password and backs up current data first.
- Daily brief: today's calendar and due items, then "What is your one must-do today?"
- Evening shutdown: wins, move what's left to tomorrow, pick tomorrow's top 3.
- The must-do and tomorrow's picks lead the Top 3.

## Phase 1, step 3: Reminders

- Tray agent checks rules and reminders every 60 seconds. Starts at Windows login.
- Reminder ladder: quiet (Today only), nudge (one notification), persistent (again after 2 hours, then every 4 hours).
- Quiet hours 10 PM to 7 AM. Urgent reminders can break through.
- After sleep, a missed reminder fires once. No backlog.
- Snooze: later today, tomorrow, this weekend, when I'm free. Check-in question after 5 snoozes.
- Reminders section on the Today view with Done and Snooze.
- Reminders screen: add a reminder (once or repeating), switch rules on and off, see when each last fired.
- Starter rule: "Task due today" at 9 AM. Quick capture times ("at 3pm") remind at that time.
- Migration 0003: reminder fields and a settings table.

## Phase 1, step 2: Calendar

- Calendar screen with day, week, and month views. Keys: D, W, M, T for today, arrows to move.
- Create, edit, and delete events. All-day events. Repeats: daily, weekdays, weekly, monthly, yearly.
- Time-block a task by dragging it onto the calendar, or click it and then click a time.
- Overlapping events sit side by side. A line marks the current time.
- Today's agenda panel now shows repeating events too.
- Esc closes the event and task editors.
- Migration 0002: events can be soft-deleted. A backup is taken before it runs.

## 0.1.0 (unreleased): Phase 1, step 1

- Tauri 2 + React + TypeScript + Tailwind app, laid out as the spec's repo layout.
- Encrypted `mylife.db` (SQLCipher). First run creates the app password. Later runs unlock with it. Lock button in the sidebar.
- Numbered migrations with a backup before each one.
- Tasks: create, edit, complete, archive, split into steps, energy tag, time estimate and actual time, due date, notes.
- Catch-up list for missed tasks. "Today" button moves one back with no penalty.
- Today view: top 3, also due today, calendar events with countdown bars, Catch-up and Inbox counts, "Just one thing" mode. Lists cap at 7 with "Show more".
- Quick capture: Ctrl+Shift+Space from any app (Ctrl+N inside). Reads dates like "next Tuesday at 3" offline. Saves to the Inbox.
- System tray icon. Closing the window keeps MyLife running.
- Scheduler logic (not wired to the agent yet): RRULE repeats in Anchorage time, month-end, quiet hours 10 PM to 7 AM, ladder levels 1 to 3, missed reminders fire once.
- Rule JSON format parsing and time/offset trigger timing.
- Windows installer (MSI) built and published to GitHub Releases on every merge to main.
- App version shown in the sidebar.
