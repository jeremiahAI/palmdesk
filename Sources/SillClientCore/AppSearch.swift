import Foundation

/// The Apps drawer's search, as Android's AppsList scores it: the field sits at the drawer's foot, under the
/// thumb, and the list is drawn bottom-up from it, so the best match is the row nearest the field.
@_spi(iOSApp) public enum AppSearch {
    /// How well `text` answers `query`, lower is better: 0 the whole name, 1 its start, 2 a word's start,
    /// 3 inside it; nil no match. An empty query matches everything at 0.
    public static func score(_ text: String, _ query: String) -> Int? {
        let q = query.trimmingCharacters(in: .whitespaces)
        if q.isEmpty { return 0 }
        guard let found = text.range(of: q, options: [.caseInsensitive, .diacriticInsensitive]) else { return nil }
        if found == text.startIndex..<text.endIndex { return 0 }
        if found.lowerBound == text.startIndex { return 1 }
        var from = text.startIndex
        while let hit = text.range(of: q, options: [.caseInsensitive, .diacriticInsensitive], range: from..<text.endIndex) {
            if hit.lowerBound > text.startIndex, !text[text.index(before: hit.lowerBound)].isLetter,
               !text[text.index(before: hit.lowerBound)].isNumber { return 2 }
            from = text.index(after: hit.lowerBound)
        }
        return 3
    }

    /// The items that match, best first (ties keep their order); `names`: what each answers to.
    public static func ranked<T>(_ items: [T], _ query: String, names: (T) -> [String]) -> [T] {
        items.enumerated()
            .compactMap { pair in names(pair.element).compactMap { score($0, query) }.min().map { (pair.offset, $0, pair.element) } }
            .sorted { ($0.1, $0.0) < ($1.1, $1.0) }
            .map(\.2)
    }
}
