import Foundation

enum SillLinks {
    static let repository = URL(string: "https://github.com/jeremiahAI/palmdesk")!
    static let download = repository.appending(path: "releases")
    static let support = repository.appending(path: "issues")
    static let privacy = repository.appending(path: "blob/main/PRIVACY.md")

    /// The viewer's update notice links to fork releases. The debug harness can override the URL.
    static var appStore: URL? {
        #if DEBUG
        if let override = UserDefaults.standard.string(forKey: "SillAppStoreURL"),
           let url = URL(string: override), url.scheme == "https", url.host != nil { return url }
        #endif
        return download
    }
}
