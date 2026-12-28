# Bank Community: Rollout and administration

Keep the programme opt-in. The registry and Issues are the source of truth;
the Project is for coordinating work and the website is an aggregate only.

## Before enabling anything

- Review and merge the base programme and website PRs separately, then the
  optional automation PR. Review the current head of each PR; no auto-merge.
- Check the website signup link on desktop and mobile, and confirm the public
  page shows only counts, never usernames, account data or platform details.
- Keep all four enable flags unset (default off) until the pilot.
- Only register volunteers after explicit agreement, via a reviewed registry
  PR; never enrol people based only on their GitHub activity.

## Administrator checklist

| Feature | Repository variable | Setup |
| --- | --- | --- |
| Combined issue response and label | `BANK_COMMUNITY_ENABLED` | Confirm existing response and opt-in signup form work without extra comments. |
| Project routing | `BANK_COMMUNITY_PROJECT_ENABLED` | [Create Project, fields and restricted App](bank-community-project.md). |
| Test and activity notifications | `BANK_COMMUNITY_NOTIFY_ENABLED` | [Create the activity issue and configure notifications](bank-community-notifications.md). |
| Website proposal | `BANK_COMMUNITY_SITE_SYNC_ENABLED` | Configure the separate website App below. |

Use [the programme guide](bank-community.md) for registry edits, shared
adapters and generated coverage. The bug-report process never requires a
patronage registration. Technical maintainers and bank testers are distinct.

## Website sync (administrator)

The weekly and relevant main-branch push triggers propose a draft PR only.
The source is freshly checked out from GiroCrab main; the website table is
re-rendered from the same validated registry and public catalogue. The rest of
`bankpatenschaft.html` is unchanged. The website PR introducing that
section and its markers must already be merged. Missing markers block writes.

1. Create a dedicated GitHub App, install it on **only** `GiroCrab/girocrab.de`,
   grant repository Contents read/write and Pull requests read/write.
   No organization Projects, issues, or administration permissions are needed.
   Do not grant bypass of branch protections; require human review on main.
2. In GiroCrab's source repository configure variable
   `BANK_COMMUNITY_SITE_APP_CLIENT_ID` and secret
   `BANK_COMMUNITY_SITE_APP_PRIVATE_KEY`. Never commit the private key.
3. Run **Bank Community Website Sync** on main with apply=false. No App secret
   is used. It must report either a coverage difference or no changes.
4. Set `BANK_COMMUNITY_SITE_SYNC_ENABLED=true` only after successful review;
   run once with apply=true when a difference exists. Check that the generated
   draft PR modifies exactly the table, has no personal information, and
   requests a manual review before any publication.
5. The automation skips unchanged coverage and never supersedes an open
   coverage PR. A later scheduled/manual run will catch up after it closes.
   If a write fails after creating the branch but before creating its PR,
   inspect the `automation/bank-community-coverage-*` branch; open its draft PR
   manually or delete that branch only after confirming it contains no human
   changes. The workflow never overwrites an existing branch.
6. On failure, disable the flag first. No direct writes to the website's main
   branch, auto-approval, auto-merge or publishing are implemented.

## Pilot (one or two banks)

1. Choose one dedicated connector and one bank on a shared adapter. Recruit
   volunteers manually and document their consent. Add only opted-in roles
   via review; check aggregated counts.
2. Run Project routing with apply=false against suitable existing issues.
   Include ambiguous, missing and explicit bank fields; verify no assignments
   are changed by the preview.
3. Enable the combined response, then Project routing individually; verify
   the existing welcome remains one comment and manual triage is preserved.
4. Dry-run notifications, then request one targeted test for a published fix
   with the testers' agreement. Ask for success/failure and platform only.
5. Preview activity reminders and confirmations. Test the website proposal
   and review its diff. Review the pilot before expanding.

Any flag can be turned off independently without impacting Banking or bug
reporting. Do not remove historical issue engagement automatically; keep
volunteer withdrawal and registry updates a human-reviewed process.
