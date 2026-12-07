import Foundation
import Testing
@testable import GiroCrabUI

@Suite struct PortalSignedURLTests {
    private func allowed(_ s: String) -> Bool {
        URL(string: s).map(PortalSignedURL.isAllowed) ?? false
    }

    @Test func acceptsVirtualHostedAndPathStyleS3() {
        #expect(allowed("https://bucket.s3.eu-west-1.amazonaws.com/doc.pdf?X-Amz-Signature=abc"))
        #expect(allowed("https://s3.eu-west-1.amazonaws.com/bucket/doc.pdf"))
        #expect(allowed("https://Bucket.S3.EU-WEST-1.amazonaws.com/doc.pdf"))
    }

    @Test func rejectsOtherHostsAndLookalikes() {
        #expect(!allowed("https://example.com/doc.pdf"))
        #expect(!allowed("https://evil-s3.eu-west-1.amazonaws.com/doc.pdf"))
        #expect(!allowed("https://s3.eu-west-1.amazonaws.com.evil.example/doc.pdf"))
        #expect(!allowed("https://bucket.s3.eu-central-1.amazonaws.com/doc.pdf"))
        #expect(!allowed("https://evil.example@s3.eu-west-1.amazonaws.com/doc.pdf"))
    }

    @Test func rejectsNonHttps() {
        #expect(!allowed("http://bucket.s3.eu-west-1.amazonaws.com/doc.pdf"))
        #expect(!allowed("file:///etc/hosts"))
    }
}
