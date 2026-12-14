import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import module
p = "Sources/SillClientCore/ControlsHandlePolicy.swift"
mutants = [
    ("farthest edge", p, "distances.min { $0.1 < $1.1 }", "distances.max { $0.1 < $1.1 }"),
    ("along unclamped", p, "Spot(edge: edge, along: min(1, max(0, along)))", "Spot(edge: edge, along: along)"),
    ("home indicator ignored", p, "room.height - clear.bottom - margin - handle.height", "room.height - margin - handle.height"),
    ("housing ignored", p, "let minX = clear.left + margin,", "let minX = margin,"),
    ("row toward the edge", p, "case .right: p = CGPoint(x: handle.minX - gap - row.width,", "case .right: p = CGPoint(x: handle.maxX + gap,"),
    ("row leaves the room", p, "return CGPoint(x: min(maxX, max(minX, p.x)), y: min(maxY, max(minY, p.y)))", "return p"),
    ("fades while open", p, "!open && idle >= fadeAfter", "idle >= fadeAfter"),
    ("fades early", p, "public static let fadeAfter: TimeInterval = 3", "public static let fadeAfter: TimeInterval = 1"),
    ("NaN stored", p, "along.isFinite else", "true else"),
    ("pill sideways", p, "edge.isSide ? CGSize(width: short, height: long)", "edge.isSide ? CGSize(width: long, height: short)"),
]
sys.exit(0 if module.mutate("controls-handle", mutants, sys.argv[1]) else 1)
