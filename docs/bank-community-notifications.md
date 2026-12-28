# Bank Community notifications and activity confirmations

This workflow is separate from the issue welcome and the Project routing.
It never automatically contacts new bug reporters. Only existing, explicitly
opted-in roles are eligible. No app UI or telemetry is added.

## Configuration (maintainers)

1. Create a dedicated, open issue titled exactly
   `[Bank Community] Activity / Aktivität`. Explain that commenting
   `/bank-confirm` confirms all of the participant's currently registered
   assignments. For partial changes, pause, or withdrawal, ask a maintainer.
   Never post banking details. Keep this issue open.
2. Set repository variable `BANK_COMMUNITY_ACTIVITY_ISSUE` to its issue number.
3. Leave repository variable `BANK_COMMUNITY_NOTIFY_ENABLED` unset or false
   until the workflows, consent language and tests have been reviewed.
4. Use **Bank Community Notifications** from Actions on the trusted default
   branch, initially with apply=false. GitHub only permits users with
   repository write access to manually dispatch the workflow.
5. Enable only after reviewing the dry-run results. No organisation App or new
   secrets are required by this workflow; issue comments use the repository token.

## Test requests

Manually dispatch operation `test`, supplying an open bug issue number, the
route ID you verified the fix for (`route_id`; nothing is sent if the issue names
another route) and the official published GiroCrab release tag containing the fix. The Release API
must report a published non-draft release and at least one uploaded asset.
Maintainers must still verify that the release actually contains the fix and
is trusted; the script cannot establish this from release metadata.

- Route matching uses the explicit visible field, not logs or all linked accounts.
- Only active testers opted into the exact bank connection are eligible.
  Shared adapter maintainers are not mistaken for testers of other banks.
- One comment per issue/release with at most five mentions; no second test
  request on that issue within seven days. Later requests prefer previously
  unmentioned testers. This is intentionally a per-issue cooldown, not a
  global user-level notification limit.
- Testers are not assigned to the issue and do not receive new permissions.
- Request only success/failure and platform; no genuine transfers, access
  credentials, account information or unredacted logs.
- Dry-run prints counts only. Requests are not triggered by new issues or PRs.

## Activity reminders and self-confirmation

The weekly schedule sends a single targeted comment to up to 20 due
participants, only when enabled. Paused and inactive assignments are not
reminded. If a person has unconfirmed assignments (more than 90 and at most
180 days since confirmation), they can be reminded no more than once every
30 days. Active participants and recently confirmed assignments are excluded.

The participant must author the exact command `/bank-confirm` as a new,
unedited comment on the coordination issue. Commands from other users,
quoted commands, bots, edited comments and paused participants are ignored.
The command confirms all current assignments; it grants no access and never
creates a registration. Confirmation dates are taken from GitHub timestamps.

Pending confirmations suppress reminder eligibility immediately. A maintainer
reviews the suggested registry changes before they become authoritative for
coverage and Project/test routing. The scheduled job never writes the registry
or opens a PR.

To obtain a proposed updated registry from GitHub, using a local authenticated
gh CLI with read access to the repository:

```sh
export GH_REPO=GiroCrab/GiroCrab
export BANK_COMMUNITY_ACTIVITY_ISSUE=1234 # replace with actual issue number
python3 scripts/bank_notify.py confirmations --proposal /tmp/bank-community-proposal.json
```

The command creates a new file, refuses to overwrite an existing file, and
prints only the number of updated assignments. Review the diff, then copy
the approved proposal to `.github/bank-community.yml`, regenerate coverage and
submit the changes as a reviewed PR. Do not publish temporary files or extra
participant lists. The GitHub workflow's `confirmations` operation reports
counts only. Confirmation without a reviewed registry update does not
automatically expand eligibility for future test requests.

## Rollout and rollback

Use synthetic issues and test participants before activation. Test duplicate
requests, stale/paused roles, exact route matching, unedited self-confirmation
and a missing release. Disable the flag immediately if needed. No live
notifications or confirmation edits have been performed by development tests.
