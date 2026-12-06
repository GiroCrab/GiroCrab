import Foundation

/// The documents API of the Amazon Visa portal hands out a short-lived S3
/// signed URL (`docs/amazon-visa-connector.md`). The app downloads it natively,
/// so only that documented host is accepted.
enum PortalSignedURL {
    private static let s3Host = "s3.eu-west-1.amazonaws.com"

    static func isAllowed(_ url: URL) -> Bool {
        guard url.scheme?.lowercased() == "https",
              url.user == nil, url.password == nil,
              let host = url.host?.lowercased() else { return false }
        return host == s3Host || host.hasSuffix("." + s3Host)
    }
}
