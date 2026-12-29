package de.girocrab.app.model

/**
 * Accounts whose bank is a FinTS institute — the only connectors that can send a batch transfer
 * (`HKCCM`) or submit a direct-debit collection (`HKDME`/`HKDSE`). Mirrors the iOS
 * `batchAccounts` / `canSubmitDebits` filters, which the core repeats as its own gate.
 */
fun batchAccounts(accounts: List<Account>): List<Account> = accounts.filter { account ->
    !account.archived &&
        !account.iban.isNullOrBlank() &&
        account.connector == ConnectorKind.FinTS &&
        account.kind in BATCH_SOURCE_KINDS
}

private val BATCH_SOURCE_KINDS = setOf(AccountKind.Giro, AccountKind.Savings, AccountKind.CreditCard)

/**
 * Accounts that can be the creditor of a direct-debit collection: an active checking account with
 * an IBAN on a FinTS connection. Mirrors the iOS `debitAccounts` filter.
 */
fun debitAccounts(accounts: List<Account>): List<Account> = accounts.filter { account ->
    !account.archived &&
        !account.iban.isNullOrBlank() &&
        account.connector == ConnectorKind.FinTS &&
        account.kind == AccountKind.Giro
}

/** Collectable through the creditor account [accountId]: the core collects a mandate only from
 * the account it belongs to, so a mandate of another account must not end up under this IBAN. */
fun DirectDebitMandate.collectableFrom(accountId: String?): Boolean =
    this.accountId == accountId && active && !(oneOff && lastCollected != null)
