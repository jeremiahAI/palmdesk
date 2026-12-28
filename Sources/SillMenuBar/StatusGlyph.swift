import AppKit

/// The Touch mark from Packaging/Palmdesk/touch-tray.svg, tinted by the menu bar: the pointer's tip in one
/// corner, the touch it makes in the opposite one, and the state's sign in the corner they leave empty.
enum StatusGlyph {
    enum State: Equatable, CaseIterable { case idle, connected, streaming, attention }

    static let size = NSSize(width: 18, height: 18)

    static let symbolFallback: NSImage? = {
        let image = NSImage(systemSymbolName: "macbook.and.ipad", accessibilityDescription: "Palmstation")
        image?.isTemplate = true
        return image
    }()

    static func image(_ state: State) -> NSImage {
        let image = NSImage(size: size, flipped: true) { _ in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            // At one pixel a point the pointer and the touch cannot trade colours where they meet and still
            // read, so there the pointer stays whole with a clear line round it.
            let pointerWhole = abs(context.ctm.a) < 1.5
            context.scaleBy(x: size.width / 1024, y: size.height / 1024)
            context.setFillColor(NSColor.black.cgColor)
            context.setStrokeColor(NSColor.black.cgColor)
            drawMark(in: context, pointerWhole: pointerWhole)
            drawSign(for: state, in: context)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "Palmstation"
        return image
    }

    /// The pointer's seven corners in the mark's 1024 box, each rounded: where its curve starts, the corner
    /// itself, and where the curve ends.
    private static let pointerCorners: [(from: CGPoint, corner: CGPoint, to: CGPoint)] = [
        (CGPoint(x: 176.6, y: 175.4), CGPoint(x: 152.0, y: 152.0), CGPoint(x: 152.0, y: 186.0)),
        (CGPoint(x: 152.0, y: 667.6), CGPoint(x: 152.0, y: 701.6), CGPoint(x: 176.6, y: 678.1)),
        (CGPoint(x: 256.7, y: 602.1), CGPoint(x: 281.3, y: 578.7), CGPoint(x: 294.9, y: 609.9)),
        (CGPoint(x: 358.2, y: 754.5), CGPoint(x: 371.8, y: 785.6), CGPoint(x: 403.0, y: 772.0)),
        (CGPoint(x: 444.1, y: 754.0), CGPoint(x: 475.3, y: 740.3), CGPoint(x: 461.3, y: 709.4)),
        (CGPoint(x: 398.7, y: 570.9), CGPoint(x: 384.8, y: 539.9), CGPoint(x: 418.8, y: 539.9)),
        (CGPoint(x: 525.3, y: 539.9), CGPoint(x: 559.3, y: 539.9), CGPoint(x: 534.7, y: 516.5)),
    ]

    private static func drawMark(in context: CGContext, pointerWhole: Bool) {
        context.saveGState()
        // Drawn 1.2 times its size about the centre, which fills the box and leaves the top right corner.
        context.translateBy(x: 512, y: 512)
        context.scaleBy(x: 1.2, y: 1.2)
        context.translateBy(x: -512, y: -512)

        let touch = CGRect(x: 267.2, y: 267.2, width: 604.8, height: 604.8)
        let pointer = CGMutablePath()
        for (index, corner) in pointerCorners.enumerated() {
            if index == 0 { pointer.move(to: corner.from) } else { pointer.addLine(to: corner.from) }
            pointer.addQuadCurve(to: corner.to, control: corner.corner)
        }
        pointer.closeSubpath()

        if pointerWhole {
            context.fillEllipse(in: touch)
            context.setBlendMode(.clear)
            context.setLineWidth(92)
            context.setLineJoin(.round)
            context.addPath(pointer)
            context.drawPath(using: .fillStroke)
            context.setBlendMode(.normal)
            context.addPath(pointer)
            context.fillPath()
        } else {
            context.addEllipse(in: touch)
            context.addPath(pointer)
            context.fillPath(using: .evenOdd)
        }
        context.restoreGState()
    }

    /// A small dot while a device is connected, a larger one while it streams, and a mark when it needs you.
    private static func drawSign(for state: State, in context: CGContext) {
        switch state {
        case .idle:
            return
        case .connected:
            context.fillEllipse(in: CGRect(x: 884 - 62, y: 146 - 62, width: 124, height: 124))
        case .streaming:
            context.fillEllipse(in: CGRect(x: 884 - 104, y: 146 - 104, width: 208, height: 208))
        case .attention:
            context.addPath(CGPath(roundedRect: CGRect(x: 840, y: 28, width: 88, height: 158),
                                   cornerWidth: 44, cornerHeight: 44, transform: nil))
            context.fillPath()
            context.fillEllipse(in: CGRect(x: 884 - 48, y: 256 - 48, width: 96, height: 96))
        }
    }
}
