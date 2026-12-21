import Foundation
import CoreGraphics
import StreamProtocol

/// Rendering adapter. The application owns its native view and layer; the core owns the callbacks.
@_spi(iOSApp) public protocol ClientDisplay: AnyObject {
    var renderQueue: DispatchQueue? { get set }
    var onVideoSize: ((CGSize) -> Void)? { get set }
    var onNeedsKeyframe: (() -> Void)? { get set }
    var onPictureBack: (() -> Void)? { get set }
    var onQuietInterruption: ((CGImage?, CGSize) -> Void)? { get set }
    var onFrameDisplayed: (() -> Void)? { get set }
    var hasDisplayedPicture: Bool { get }
    func captureQuietPicture() -> CGImage?
    func awaitDisplayedFrame()
    func cancelDisplayedFrame()
    var sceneObject: AnyObject? { get }
    var sceneInFront: Bool? { get }
    func acceptsActivation(_ notification: Notification) -> Bool
    func apply(_ sets: ParameterSets)
    func enqueue(_ data: Data, isKeyframe: Bool)
    func blank()
    func clear()
    func checkPicture(_ reason: String)
    func setFrozen(_ on: Bool)
}

/// iOS application integration, installed once before any clients are created. No UI dependency in the core.
@_spi(iOSApp) public enum ClientUIHooks {
    public static var makePictureController: (StreamClient) -> AnyObject? = { _ in nil }
    public static var endPicture: (StreamClient, String) -> Void = { _, _ in }
    public static var makeDisplay: () -> any ClientDisplay = { EmptyClientDisplay() }
    public static var sessionListed: (StreamClient) -> Void = { _ in }
    public static var idleUpdate: () -> Void = {}
    public static var idleUsed: () -> Void = {}
    public static var pictureUpdate: () -> Void = {}
    public static var pictureUsed: (StreamClient) -> Void = { _ in }
    public static var menusChanged: (StreamClient) -> Void = { _ in }
    public static var pictureSupported: () -> Bool = { false }
}

private final class EmptyClientDisplay: ClientDisplay {
    var renderQueue: DispatchQueue?
    var onVideoSize: ((CGSize) -> Void)?
    var onNeedsKeyframe: (() -> Void)?
    var onPictureBack: (() -> Void)?
    var onQuietInterruption: ((CGImage?, CGSize) -> Void)?
    var onFrameDisplayed: (() -> Void)?
    var hasDisplayedPicture: Bool { false }
    func captureQuietPicture() -> CGImage? { nil }
    func awaitDisplayedFrame() {}
    func cancelDisplayedFrame() {}
    var sceneObject: AnyObject? { nil }
    var sceneInFront: Bool? { nil }
    func acceptsActivation(_ notification: Notification) -> Bool { true }
    func apply(_ sets: ParameterSets) {}
    func enqueue(_ data: Data, isKeyframe: Bool) {}
    func blank() {}
    func clear() {}
    func checkPicture(_ reason: String) {}
    func setFrozen(_ on: Bool) {}
}
