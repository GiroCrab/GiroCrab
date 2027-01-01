package de.girocrab.app.security

import de.girocrab.app.model.MandateScheme

// The transfer flow in the app's own types.
//
// `TransferSession.start()`, `submitCode()`, `poll()`, `confirmPayee()` and `cancel()` are `suspend`
// in the UniFFI bindings, so they cannot be driven through the reflection layer the read paths use
// (a suspend function is a Java method with a `Continuation`). The generated session therefore gets
// a thin adapter ([CoreTransferRun] in NativeVault.kt) that maps every step into these types — and
// these types are what the ViewModel, the UI and the tests see, so a fake can drive the whole state
// machine without a native library.

/** A SEPA transfer as the vault's `begin_transfer` takes it. `executionDate` is `YYYY-MM-DD`. */
data class TransferRequest(
    val accountId: Long,
    val recipientName: String,
    val recipientIban: String,
    val recipientBic: String?,
    val amountCents: Long,
    val purpose: String,
    val instant: Boolean,
    val executionDate: String?,
)

/**
 * A saved transfer template (`list_transfer_templates` / `save_transfer_template`). `id == 0`
 * creates a new one; the core trims and validates name, recipient and IBAN itself.
 */
data class TransferTemplate(
    val id: Long,
    val name: String,
    val recipientName: String,
    val recipientIban: String,
    val recipientBic: String,
    val defaultAmountCents: Long?,
    val defaultPurpose: String,
)

/** What to do with a standing order at the bank (`StandingOrderAction` in the core). */
enum class StandingOrderAction { CREATE, CHANGE, DELETE }

/**
 * Create, change or delete a standing order as the vault's `begin_standing_order` takes it.
 * `interval` and `execDay` are the core's `u32` values; the core validates them.
 */
data class StandingOrderRequest(
    val accountId: Long,
    val action: StandingOrderAction,
    val orderRowId: Long?,
    val recipientName: String,
    val recipientIban: String,
    val recipientBic: String?,
    val amountCents: Long,
    val purpose: String,
    val firstDate: String,
    val lastDate: String?,
    val timeUnit: String,
    val interval: Int,
    val execDay: Int,
)

/** One payment of a batch transfer (`BatchPaymentInput` in the core). */
data class BatchPayment(
    val name: String,
    val iban: String,
    val bic: String?,
    val amountCents: Long,
    val purpose: String,
)

/** A batch transfer (Sammelüberweisung, HKCCM) as `begin_batch_transfer` takes it. */
data class BatchTransferRequest(
    val accountId: Long,
    val payments: List<BatchPayment>,
    /** true = one booking for the sum, false = one booking per payment. */
    val batchBooking: Boolean,
    /** Optional future execution date `YYYY-MM-DD`. */
    val executionDate: String?,
)

/** One debtor to collect from in a collection run (`CollectionItem` in the core). */
data class CollectionItem(
    val mandateId: Long,
    val amountCents: Long,
    /** Empty = the mandate's default purpose. */
    val purpose: String,
    /** Last collection under the mandate (`FNAL`; ignored for one-off mandates). */
    val lastCollection: Boolean,
)

/** Hands one group of a collection run to the bank (`begin_direct_debit`). */
data class DirectDebitRequest(
    val accountId: Long,
    val items: List<CollectionItem>,
    /** Due date `YYYY-MM-DD`. */
    val collectionDate: String,
    /** Sequence type (`FRST`, `RCUR`, `OOFF`, `FNAL`) of the file being submitted. */
    val sequence: String,
    /** B2B only: the user confirmed the mandates are on file at the debtors' banks. */
    val b2bConfirmed: Boolean,
    /** true = the bank books one sum, false = one booking per collection. */
    val batchBooking: Boolean,
)

/** A ready `pain.008` message as `build_collection_files` answers it. */
data class DebitFile(
    val fileName: String,
    val scheme: MandateScheme,
    /** `FRST`, `RCUR`, `OOFF` or `FNAL`. */
    val sequence: String,
    val count: Int,
    val totalCents: Long,
    val xml: String,
    /** Mandates in this file (`mark_files_collected` / `begin_direct_debit` scope). */
    val mandateIds: List<Long>,
)

/** What the bank asks the user to do before the order is approved (`ChallengeKind` in the core). */
enum class ChallengeKind {
    /** Type a code (SMS/app TAN). */
    CODE,

    /** Scan the photoTAN/chipTAN image, then type the code. */
    IMAGE_CODE,

    /** Approve in the bank's own app; only polling helps. */
    PUSH,

    /** Open the bank's page in the browser, then paste what comes back. */
    REDIRECT,

    /** Nothing to do, a longer download runs; `message` says how far. */
    PROGRESS,
}

/**
 * One bank challenge. `image` carries the PNG/JPEG of a photoTAN code — the only field the UI has to
 * start a picture with, everything else is text the bank wrote.
 */
class TransferChallenge(
    val kind: ChallengeKind,
    val title: String,
    val message: String,
    val methodName: String,
    val redirectUrl: String?,
    val image: ByteArray?,
    val expiresInSeconds: Int?,
    val pollIntervalSeconds: Int,
)

/** Result of the recipient name check (Verification of Payee, `PayeeMatch` in the core). */
enum class PayeeMatch {
    /** Name matches the account holder. */
    MATCH,

    /** Name is close; [PayeeCheck.bankName] holds the account holder's name. */
    CLOSE_MATCH,

    /** Name does not match the account holder. */
    NO_MATCH,

    /** The check could not be carried out (`reason` says why). */
    NOT_POSSIBLE,
}

/** The bank's answer to the name check; `notice` is the text it wants shown before sending anyway. */
data class PayeeCheck(
    val result: PayeeMatch,
    val enteredName: String,
    val iban: String,
    val bankName: String?,
    val reason: String?,
    val notice: String?,
)

/**
 * An executed transfer. `recordError` means the bank took the order but storing it failed: nothing
 * may be resent, and the user has to be told about the booking that is missing.
 */
data class TransferOutcome(
    val instant: Boolean,
    val endToEndId: String,
    val recordError: String?,
)

/** Progress of the state machine, one variant per `TransferStep` in the core. */
sealed interface TransferStep {

    data class NeedsChallenge(val challenge: TransferChallenge) : TransferStep

    data class StillWaiting(val challenge: TransferChallenge) : TransferStep

    /** Name check did not confirm the recipient: confirm, or cancel. */
    data class NeedsPayeeConfirmation(val check: PayeeCheck) : TransferStep

    data class Finished(val outcome: TransferOutcome) : TransferStep

    /** SEPA Instant was not possible and nothing was approved or sent. */
    data class InstantDeclined(val reason: String) : TransferStep

    /**
     * The order reached the bank but the result is unclear — it MAY have been executed. Never resend
     * automatically; the booking is marked "Status unklar" unless that write failed too.
     */
    data class OutcomeUnknown(val reason: String, val endToEndId: String) : TransferStep
}

/**
 * Result of cancelling. Only [Cancelled] means the bank confirmed that nothing can be paid any more;
 * everything else leaves the order tracked, and cancelling again re-checks before anything is resent.
 */
sealed interface TransferCancel {
    data object Cancelled : TransferCancel

    /** The bank took the request but still shows the order as open. */
    data class Pending(val reason: String) : TransferCancel

    /** No answer (network, timeout): it may or may not be cancelled. */
    data class Unknown(val reason: String) : TransferCancel

    /** The bank refused the cancellation; the order is still open or already executed. */
    data class Failed(val reason: String) : TransferCancel
}

/**
 * An order that reached the bank with an unclear result. It MAY have been executed, so there is no
 * retry: the user has to look at the account, and a resend would be a second payment.
 */
data class TransferUnknown(val reason: String, val endToEndId: String)

/**
 * A running transfer session. Implemented by [CoreTransferRun] over the generated bindings; tests
 * drive the ViewModel with their own implementation.
 */
interface TransferRun : AutoCloseable {
    /** True while the bank wants the order itself approved (not just a TAN for a login). */
    fun awaitsOrderApproval(): Boolean

    suspend fun start(): TransferStep

    suspend fun submitCode(code: String): TransferStep

    suspend fun poll(): TransferStep

    suspend fun confirmPayee(): TransferStep

    suspend fun cancel(): TransferCancel
}
