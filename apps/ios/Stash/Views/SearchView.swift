import SwiftUI

struct SearchView: View {
    @Environment(AppModel.self) private var app
    @State private var query = ""
    @State private var hits: [Hit] = []
    @State private var searching = false
    @State private var error: String?
    @State private var opener = Opener()
    @State private var kind = "all"

    var body: some View {
        NavigationStack {
            Group {
                if query.trimmingCharacters(in: .whitespaces).isEmpty {
                    ContentUnavailableView("Search your files", systemImage: "magnifyingglass", description: Text("Find files by name, by what's inside them, or by meaning. Photos and scans with text are searchable too."))
                } else if let error, hits.isEmpty {
                    ContentUnavailableView("Search failed", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if hits.isEmpty && !searching {
                    ContentUnavailableView.search(text: query)
                } else {
                    List(hits) { h in
                        Group {
                            if h.isDir { NavigationLink(value: h.entry) { HitRow(hit: h) } }
                            else { Button { opener.open(h.entry, api: app.api) } label: { HitRow(hit: h) }.buttonStyle(.plain) }
                        }
                    }
                    .listStyle(.plain)
                }
            }
            .navigationTitle("Search")
            .navigationDestination(for: Entry.self) { e in BrowserView(path: e.path, title: e.name) }
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Names, contents, meaning")
            .searchScopes($kind) {
                Text("All").tag("all"); Text("Documents").tag("document"); Text("Images").tag("image"); Text("PDF").tag("pdf")
            }
            .overlay(alignment: .top) { if searching { ProgressView().padding(.top, 8) } }
            .fileViewer(opener)
            .task(id: "\(query)|\(kind)") { await search() }
        }
    }

    private func search() async {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty, let api = app.api else { hits = []; return }
        try? await Task.sleep(for: .milliseconds(280)) // debounce: a new keystroke cancels this task
        if Task.isCancelled { return }
        searching = true; defer { searching = false }
        do {
            let r: SearchResponse = try await api.get("/search", query: ["q": q, "type": kind == "all" ? nil : kind, "limit": "40"])
            if !Task.isCancelled { hits = r.hits; error = nil }
        } catch is CancellationError {} catch { if !Task.isCancelled { self.error = error.localizedDescription } }
    }
}

struct HitRow: View {
    let hit: Hit
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Thumb(entry: hit.entry)
            VStack(alignment: .leading, spacing: 3) {
                Text(hit.name).font(.body).lineLimit(2)
                if let s = hit.snippet, !s.isEmpty { Text(attributed(s)).font(.footnote).foregroundStyle(.secondary).lineLimit(3) }
                Text(parent + (hit.loc.map { " · \($0)" } ?? "")).font(.caption).foregroundStyle(.tertiary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }
    private var parent: String { (hit.path as NSString).deletingLastPathComponent }
    private func attributed(_ segs: [Seg]) -> AttributedString {
        var out = AttributedString()
        for s in segs {
            var a = AttributedString(s.t)
            if s.h { a.backgroundColor = UIColor(Theme.mark); a.foregroundColor = .primary; a.font = .footnote.bold() }
            out += a
        }
        return out
    }
}
