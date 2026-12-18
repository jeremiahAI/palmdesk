import AppKit

/// The ring and pointer from Packaging/Palmdesk/press-tray.svg, tinted by the menu bar.
enum StatusGlyph {
    enum State: Equatable, CaseIterable { case idle, connected, streaming, attention }

    static let size = NSSize(width: 21, height: 18)

    static let symbolFallback: NSImage? = {
        let image = NSImage(systemSymbolName: "macbook.and.ipad", accessibilityDescription: "Palmdesk")
        image?.isTemplate = true
        return image
    }()

    static func image(_ state: State) -> NSImage {
        let image = NSImage(size: size, flipped: true) { _ in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            drawMark(in: context)
            drawBadge(for: state, in: context)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "Palmdesk"
        return image
    }

    private static func drawMark(in context: CGContext) {
        context.saveGState()
        context.translateBy(x: 2, y: 1)
        context.scaleBy(x: 16 / 1024, y: 16 / 1024)
        context.setFillColor(NSColor.black.cgColor)
        context.setStrokeColor(NSColor.black.cgColor)
        context.setLineWidth(116)
        context.strokeEllipse(in: CGRect(x: 124, y: 85, width: 528, height: 528))

        context.translateBy(x: 377, y: 315)
        context.rotate(by: -35 * .pi / 180)
        context.scaleBy(x: 1.037, y: 1.037)
        let pointer = CGMutablePath()
        pointer.move(to: CGPoint(x: -26, y: 43))
        pointer.addQuadCurve(to: CGPoint(x: 26, y: 43), control: CGPoint(x: 0, y: -9))
        pointer.addLine(to: CGPoint(x: 251, y: 471))
        pointer.addQuadCurve(to: CGPoint(x: 221, y: 503), control: CGPoint(x: 272, y: 514))
        pointer.addLine(to: CGPoint(x: 91, y: 474))
        pointer.addLine(to: CGPoint(x: 91, y: 651))
        pointer.addQuadCurve(to: CGPoint(x: 70, y: 671), control: CGPoint(x: 91, y: 671))
        pointer.addLine(to: CGPoint(x: -70, y: 671))
        pointer.addQuadCurve(to: CGPoint(x: -91, y: 651), control: CGPoint(x: -91, y: 671))
        pointer.addLine(to: CGPoint(x: -91, y: 474))
        pointer.addLine(to: CGPoint(x: -221, y: 503))
        pointer.addQuadCurve(to: CGPoint(x: -251, y: 471), control: CGPoint(x: -272, y: 514))
        pointer.closeSubpath()
        context.addPath(pointer)
        context.fillPath()
        context.restoreGState()
    }

    private static func drawBadge(for state: State, in context: CGContext) {
        let diameter: CGFloat
        switch state {
        case .idle: return
        case .connected: diameter = 3
        case .streaming: diameter = 5
        case .attention: diameter = 7
        }
        let badge = CGRect(x: size.width - diameter - 1, y: size.height - diameter - 1,
                           width: diameter, height: diameter)
        context.setBlendMode(.clear)
        context.fillEllipse(in: badge.insetBy(dx: -1, dy: -1))
        context.setBlendMode(.normal)
        context.setFillColor(NSColor.black.cgColor)
        if state == .streaming {
            context.fill(badge)
        } else {
            context.fillEllipse(in: badge)
        }
    }
}
