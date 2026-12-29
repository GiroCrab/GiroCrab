# Bankpatenschaften / Bank Community

GiroCrab needs volunteers to help maintain and test access to banks, brokers and payment providers. Bank names describe integrations, not a partnership with a provider. / GiroCrab sucht freiwillige Entwickler und Tester, unabhängig von Banken und Finanzdienstleistern.

- **Bank Tester:** Help reproduce bugs and verify project-controlled test builds with your own connection. No coding required; no real transfers required. / Hilf bei Fehlern und Tests, auch ohne Programmierkenntnisse.
  A good first contribution, mainly for FinTS banks: in GiroCrab on macOS, iOS or Linux, open Settings → Banks, select the connection, choose "Copy bank capabilities" and paste the report into the sign-up form. It lists what the bank offers (such as transaction formats, history window and TAN methods), not whether it works in GiroCrab, so it does not replace a test. It names the bank and its bank code; read it before posting, because the issue is public. / Ein guter erster Beitrag, vor allem bei FinTS-Banken: in GiroCrab unter macOS, iOS oder Linux Einstellungen → Banken öffnen, den Bankzugang anklicken, „Bank-Fähigkeiten kopieren“ wählen und den Bericht ins Anmeldeformular einfügen. Er zeigt, was die Bank anbietet (etwa Umsatzformate, Abrufzeitraum und TAN-Verfahren), nicht, ob es in GiroCrab funktioniert, und ersetzt daher keinen Test. Er nennt Bank und BLZ; bitte vor dem Absenden durchlesen, denn das Issue ist öffentlich.
- **Bank Maintainer:** Maintain a shared adapter or a dedicated connector, triage bugs and coordinate tests. The role does not grant GitHub permissions or replace independent review. / Technische Betreuung einer Schnittstelle, ohne automatische Schreib- oder Merge-Rechte.
- **Gelegenheits-Tester / Occasional tester:** Offer to verify a fix in the issue without joining the programme.

[Join / Mitmachen](https://github.com/GiroCrab/GiroCrab/issues/new?template=bank-volunteer.yml) · [Coverage / Betreuungsübersicht](bank-coverage.md)

## Privacy / Datenschutz

Sign-up is public and voluntary. A maintainer checks explicit consent before listing a GitHub login. Issue history, Git history and forks may retain copies even after removal. Never share credentials, IBANs, real transactions, bank statements or unredacted logs; use the existing security reporting process for vulnerabilities. Test only builds produced/reviewed by the project, never arbitrary PR executables with real bank logins. You can pause, update or withdraw participation by contacting the maintainers. Removal is not a promise of history erasure. No app telemetry or new app-side recruiting dialogs.

## Maintainer procedure

1. Review the public volunteer issue, confirm the role and consent, then update `.github/bank-community.yml` through a reviewed PR. Never populate it using a candidate research list. Keep the GitHub login as the key; no duplicated persons. Only record relevant role, public routing ID, platform and date.
2. The registry uses the JSON subset of YAML 1.2 for strict, duplicate-aware parsing using Python's standard library. `connection` identifies a route, not a bank account. Dedicated routes reuse `ConnectorKind::as_str`; shared directory routes use the public `fints:<BLZ>` and `enablebanking:<CC>:<ASPSP>` keys; curated rows without a dedicated kind use `matrix:<exact BANK_MATRIX name>`. The generator validates each route against the live catalogue. FinTS and Enable Banking share their technical maintainers.
3. Set `coverage_as_of` to the date of the current review, then run `python3 scripts/bank_community.py generate`. Commit the registry and generated Markdown/JSON together. `python3 scripts/bank_community.py check` validates reproducibility. Counts use the snapshot date, live outreach uses the current UTC date. The weekly read-only check reports aggregate activity; after 90 days an assignment is unconfirmed, after 180 inactive. Review a new snapshot when counts change; no auto-enrolment or automated commits to main.
4. First rollout: create the issue labels `bank-related` and `bank-community-application` and Project after maintainer review; configure GitHub's built-in auto-add for `label:bank-related is:issue` and avoid duplicate PR cards. Suggested status: Triage, Ready, In Progress, Awaiting Testing, In Review, Done. Use native Assignees and manual triage; an optional organisation Projects GitHub App would be needed for custom-field API writes. Do not grant organisation access just for initial tests. Close issues as not planned separately from verified fixes.
5. The existing Issue AI Invite workflow remains the only automated welcome comment. Community outreach is disabled unless the repository variable `BANK_COMMUNITY_ENABLED` is exactly `true`. It routes open issues whose current title starts with `[BUG]` and matches an explicitly provided optional visible `Bank / Konnektor` field, not the list of all connections or logs. Ambiguity is left for triage. Registered (including paused/unconfirmed), invitees whose bot comment was created within the past 30 days and people with pending applications are excluded. The application form uses `bank-community-application`; keep this label on open applications even if titles change. Title prefix and visible role/participation form headings are fallbacks if the label is absent; quoted examples and hidden text do not identify an application. Form headings alone do not suppress a normal bug-report welcome. None of these markers constitutes consent. Runs are queued per author; use the current issue and respect explicit label removal. If the prefix was removed, restore it and rerun the original workflow. If a welcome already exists, a rerun reconciles only the `bank-related` label: no second welcome or later invitation is sent. If the current issue or label history cannot be read, suppress outreach, preserve the normal welcome and fail visibly so routing can be retried. If the optional history budget is exhausted, suppress outreach and preserve the ordinary welcome. Test requests should be triggered by an authorised maintainer only after a trusted build exists; do not infer bank ownership from issue content.
   **Limits:** GitHub provides no atomic check-and-set for issue labels and comments. A reporter or maintainer editing concurrently can still race the bot between its reads and writes. Maintainers should correct stale labels or Project items manually; the bot does not undo human changes or send a second invitation. The field parser is intentionally conservative: ambiguous markup (including inline HTML comment openers with a later closing delimiter) is left to manual triage.
6. No write permission or team membership follows from this role. For assignment use the existing self-assignment process and normal maintainer review.

For the optional second-stage Project automation, see [Project setup and test procedure](bank-community-project.md).
For opt-in test requests and self-confirmation, see [Notifications and confirmations](bank-community-notifications.md).

## Route lookup

The [coverage table](bank-coverage.md) contains curated connections and directory entries with registered testers, not the entire catalogue. For other banks use these public directories:

- [FinTS directory](../girocrab-core/data/fints_directory.tsv): search for the exact bank name (including city, if present); enter `fints:<BLZ>` using the bank's public eight-digit code, e.g. `fints:12030000`.
- [Enable Banking directory](../girocrab-core/data/psd2_directory.tsv): enter `enablebanking:<country>:<ASPSP>` using the exact country code and provider name from the row.
- For curated routes use the exact non-generic route ID from the coverage table, e.g. `matrix:ING` or `traderepublic`. The generic IDs `fints` and `enablebanking` require a directory-specific ID from the lists above. An exact bank name followed by ` | ` and adapter ID works only if unique; ambiguous names require an exact route ID. A directory entry with the same name and adapter as a curated route (ING, Consorsbank, …) counts as that route, under either ID. For PayPal enter the case-sensitive dedicated ID `paypal` or `PayPal | paypal` for direct access, or the exact PSD2 route ID (e.g. `matrix:PayPal (DE)` or `enablebanking:DE:PayPal`). The display name `PayPal` alone is not accepted.

The optional issue field accepts these public identifiers only; never enter account details. Leave it empty if unsure. / Bei Unsicherheit das optionale Feld leer lassen.

## Local verification and website

Before running the site command, check out the website feature branch containing `bankpatenschaft.html` with exactly one `<!-- sync:bank-community:start -->` and `<!-- sync:bank-community:end -->` marker pair.

```
python3 -m unittest scripts/test_bank_community.py scripts/test_sync_docs.py
python3 scripts/bank_community.py check
python3 scripts/bank_community.py site --site ../girocrab.de/bankpatenschaft.html
```

The site generation is static and contains only aggregate coverage, no participant names or dates tied to individuals. The registration link leads to GitHub. Preview the website feature branch before publishing. The existing docs/website sync can reuse this generator; first-rollout PRs should be reviewed, not pushed straight to the production site.

## Rollout checklist

- [ ] Approve the project and feature-freeze exception for this community feature, review the workflow in draft.
- [ ] Validate an invented test registry locally; leave production participants empty until opt-in.
- [ ] Review/Create Project and needed labels with organisation access; test the native Project configuration in a test issue or repository.
- [ ] Verify the existing AI invitation and community addition with a synthetic issue, then enable `BANK_COMMUNITY_ENABLED` only after review.
- [ ] Ensure the website page exists and contains exactly one community marker pair before generating it.
- [ ] Review website independently and publish via the normal process.

For configuration and the pilot sequence, see the [rollout checklist](bank-community-rollout.md).
