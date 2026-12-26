# Bank Community Project (second rollout stage)

This follow-up depends on the Bank Community registry and the initial issue workflow.
The main PR must be reviewed before this branch is proposed against upstream main.
The Project workflow is disabled by default; the ordinary issue welcome is unchanged.

## Organisation administrator checklist

1. Create or choose an organisation Project named **Bank Community** and link it to
   the GiroCrab repository. Use a private test Project initially. Record its number
   from the Project URL.
2. Create three unique **Text** fields with these exact names:
   `Bank`, `Route ID`, `Connector`. Text fields reuse catalogue IDs without a
   manually maintained option list. Use the existing native Status and Assignees
   fields; configure built-in workflows for initial status, closing and reopening.
   Recommended views: Triage, by Connector, Awaiting Testing, Unassigned.
3. If desired, configure the native Auto-add filter `is:issue label:bank-related`
   for GiroCrab/GiroCrab. The App also adds the issue idempotently; there is never a
   second Project card for the same issue. Leave automatic closing to GitHub.
4. Create an organisation-owned GitHub App, e.g. GiroCrab Community Bot.
   Grant **Organisation Projects: read/write**, **Repository Issues: read**,
   and mandatory Metadata: read. Install for the GiroCrab repository only.
   No Contents write, PR write or organisation administration permission.
   The native repository token handles assignment separately.
5. Under Repository Settings > Secrets and variables > Actions, configure:
   - variable `BANK_COMMUNITY_PROJECT_NUMBER`: the positive Project number;
   - variable `BANK_COMMUNITY_APP_CLIENT_ID`: App client ID;
   - secret `BANK_COMMUNITY_APP_PRIVATE_KEY`: App private key, never committed
     or pasted into an issue/PR/chat;
   - variable `BANK_COMMUNITY_PROJECT_ENABLED`: leave unset or `false`.
6. After approved code is available in the default branch, run **Bank Community
   Project** manually with a synthetic open issue and apply=false. This uses
   the repository token for reads only and needs no App credentials.
7. For a live test, use a test Project, a synthetic issue and a registry with no
   production participants. Enable the flag in coordination with maintainers;
   this also enables automatic processing of newly opened bug issues.
   Run the same workflow with apply=true; verify that reruns create no duplicate
   cards or comments, preserve existing assignments and leave manually edited
   routing fields alone. Disable immediately if anything is wrong.

## Behaviour and limitations

Only open, non-bot bug reports with an exact visible route are eligible.
The workflow reads the current issue via REST. It does not depend on a label
event emitted by the other workflow's repository token. Native Project
auto-add and API addition may coexist. Existing items with conflicting routing
fields or archived items are left for manual triage; blank fields are filled.
GitHub has no atomic compare-and-set for Project text fields; avoid simultaneous
manual changes during the short routing run. Per-issue workflow concurrency
prevents two automation runs from competing.

Only active opted-in technical maintainers of the route's adapter are eligible.
The first assignable login in case-insensitive alphabetical order is chosen
if the issue is not already assigned. No roles create repository permissions.
Existing assignees are never removed. Non-assignable maintainers stay in
manual triage. The registry remains the sole source of truth for participation.
No tester is tagged or assigned by this workflow. The dry-run prints only
public route metadata and candidate counts, not account details or names.

The separate [notification and confirmation workflow](bank-community-notifications.md)
requires its own review. Requests are explicit and refer to an official Project release.
They do not change the existing issue welcome.
No live Project API test is possible before organisation configuration.

## Local verification

```sh
python3 -m unittest scripts/test_bank_community.py scripts/test_bank_project.py scripts/test_sync_docs.py
python3 scripts/bank_project.py --issue-file /path/to/synthetic-issue.json
```

The fixture must represent an open GitHub bug issue with a visible
`### Bank / Konnektor` field. Local fixtures are always dry-run.
