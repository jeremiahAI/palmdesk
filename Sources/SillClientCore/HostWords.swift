/// Host wording when no display name is available. Pass nil before knowing the host,
/// and "macos" for a known host that predates the OS field.
@_spi(iOSApp) public enum HostWords {
    public static func kind(_ os: String?) -> String {
        switch os {
        case "macos": return "Mac"
        case "windows": return "PC"
        default: return "computer"
        }
    }

    public static func displayName(_ os: String?) -> String {
        os == "macos" || os == "windows" ? kind(os) : "Computer"
    }

    public static func your(_ os: String?) -> String { "your " + kind(os) }
    public static func the(_ os: String?) -> String { "the " + kind(os) }
    public static func sentence(_ os: String?) -> String { "The " + kind(os) }
}
