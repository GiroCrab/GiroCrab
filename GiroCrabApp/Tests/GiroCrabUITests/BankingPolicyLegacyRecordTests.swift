import CryptoKit
import Foundation
import XCTest
@testable import GiroCrabUI

/// Turning on ML-DSA-65 must not lift a block from a policy the device
/// accepted while only Ed25519 was required.
@MainActor
final class BankingPolicyLegacyRecordTests: XCTestCase {
    private let blockingJSON = Data("""
    {"schema":1,"sequence":7,"rules":[{"distribution":["developer-id","mac-app-store","ios"],"minimumVersion":"99.0"}]}
    """.utf8)

    private let pqKey = Data(repeating: 1, count: 1952).base64EncodedString()

    private func makePolicy(store: BankingPolicyStore, key: Curve25519.Signing.PrivateKey) -> BankingPolicy {
        BankingPolicy(
            publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
            pqPublicKeys: [pqKey],
            store: store,
            fetcher: nil,
            bundled: nil,
            distribution: .developerID,
            bundleVersion: "1.0.0"
        )
    }

    func testStoredEd25519OnlyRecordKeepsBlockOncePQKeysAreSet() throws {
        let key = Curve25519.Signing.PrivateKey()
        let store = MemoryBankingPolicyStore()
        try store.save(StoredBankingPolicy(
            json: blockingJSON, signature: try key.signature(for: blockingJSON), verifiedOnline: true
        ))

        let policy = makePolicy(store: store, key: key)

        XCTAssertEqual(policy.document?.sequence, 7)
        XCTAssertTrue(policy.verifiedOnline)
        XCTAssertEqual(policy.gate?.reason, .outdated)
        XCTAssertEqual(policy.gate?.all, true)
    }

    func testStoredRecordWithInvalidPQSignatureIsNotTrusted() throws {
        let key = Curve25519.Signing.PrivateKey()
        let store = MemoryBankingPolicyStore()
        try store.save(StoredBankingPolicy(
            json: blockingJSON, signature: try key.signature(for: blockingJSON),
            pqSignature: Data(repeating: 0, count: 3309), verifiedOnline: true
        ))

        let policy = makePolicy(store: store, key: key)

        XCTAssertNil(policy.document)
        XCTAssertFalse(policy.verifiedOnline)
    }
}
