import AVKit
import Combine
import PDFKit
import QuickLook
import SwiftUI

/// What kind of viewer a file gets.
enum ViewKind {
    case pdf, image, text, markdown, csv, media, other

    private static let textExts: Set<String> = ["txt", "text", "log", "json", "jsonl", "xml", "yml", "yaml", "toml", "ini", "conf", "cfg", "env", "sh", "zsh", "bash",
        "py", "js", "jsx", "ts", "tsx", "swift", "rs", "go", "c", "h", "cpp", "hpp", "cc", "java", "kt", "rb", "php", "html", "htm", "css", "scss", "sql", "gitignore",
        "dockerfile", "makefile", "tex", "rtf_", "srt", "vtt", "diff", "patch", "lock"]

    init(_ e: Entry) {
        let x = (e.ext ?? "").lowercased()
        let m = e.mime ?? ""
        if x == "pdf" { self = .pdf }
        else if x == "csv" || x == "tsv" { self = .csv }
        else if x == "md" || x == "markdown" { self = .markdown }
        else if m.hasPrefix("image/") && x != "svg" { self = .image }
        else if m.hasPrefix("video/") || m.hasPrefix("audio/") { self = .media }
        else if Self.textExts.contains(x) || (m.hasPrefix("text/") && x != "svg" && x != "rtf") { self = .text }
        else { self = .other } // Office files, archives, SVG… Quick Look handles what it can
    }
}

/// Full-screen viewer: PDFs, images, text and code, Markdown, CSV and audio/video are shown right in the app;
/// anything else falls back to Quick Look.
struct FileViewer: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let entry: Entry

    private enum Phase { case loading, ready(Loaded), failed(String) }
    private enum Loaded {
        case pdf(URL), image(UIImage), text(String, truncated: Bool), markdown(String), csv(CSVTable), media(StreamingPlayer), other(URL)
    }
    @State private var phase: Phase = .loading
    @State private var local: URL?
    @State private var editing = false

    var body: some View {
        NavigationStack {
            Group {
                switch phase {
                case .loading:
                    VStack(spacing: 14) { ProgressView().controlSize(.large); Text("Opening \(entry.name)…").font(.subheadline).foregroundStyle(.secondary) }
                case .failed(let m):
                    ContentUnavailableView { Label("Couldn't open this file", systemImage: "exclamationmark.triangle") } description: { Text(m) } actions: { Button("Try Again") { Task { await load() } }.buttonStyle(.bordered) }
                case .ready(let l):
                    content(l)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(.systemBackground))
            .navigationTitle(entry.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                if entry.isEditable && entry.canWrite { ToolbarItem(placement: .primaryAction) { Button("Edit") { editing = true }.bold() } }
                if let local { ToolbarItem(placement: .primaryAction) { ShareLink(item: local) } }
            }
        }
        .task { await load() }
        .fullScreenCover(isPresented: $editing) { DocumentEditor(entry: entry, onSaved: { Task { await load() } }) }
    }

    @ViewBuilder private func content(_ l: Loaded) -> some View {
        switch l {
        case .pdf(let u): PDFKitView(url: u).ignoresSafeArea(edges: .bottom)
        case .image(let i): ZoomableImage(image: i).ignoresSafeArea(edges: .bottom)
        case .text(let t, let truncated):
            TextViewer(text: t).ignoresSafeArea(edges: .bottom)
                .safeAreaInset(edge: .bottom) { if truncated { Banner(text: "Showing the first part of a large file. Share it to see everything.", systemImage: "scissors") } }
        case .markdown(let t): MarkdownView(text: t)
        case .csv(let t): CSVView(table: t)
        case .media(let p): MediaView(player: p, name: entry.name, isVideo: entry.isVideo)
        case .other(let u): QuickLookView(url: u).ignoresSafeArea(edges: .bottom)
        }
    }

    private func load() async {
        guard let api = app.api else { return }
        phase = .loading
        let kind = ViewKind(entry)
        do {
            if kind == .media {
                phase = .ready(.media(StreamingPlayer(api: api, path: entry.path)))
                return
            }
            let url = try await api.download(entry)
            local = url
            switch kind {
            case .pdf:
                guard PDFDocument(url: url) != nil else { phase = .ready(.other(url)); return }
                phase = .ready(.pdf(url))
            case .image:
                if let img = UIImage(contentsOfFile: url.path) { phase = .ready(.image(img)) } else { phase = .ready(.other(url)) }
            case .text, .markdown, .csv:
                let (text, truncated) = try await Task.detached { try Self.readText(url) }.value
                switch kind {
                case .markdown: phase = .ready(.markdown(text))
                case .csv: phase = .ready(.csv(await Task.detached { CSVTable.parse(text, tab: entry.ext?.lowercased() == "tsv") }.value))
                default: phase = .ready(.text(text, truncated: truncated))
                }
            default: phase = .ready(.other(url))
            }
        } catch is CancellationError {} catch { phase = .failed(error.localizedDescription) }
    }

    /// Reads up to 2 MB as UTF-8 (falling back to Latin-1), so a huge log can't freeze the app.
    nonisolated private static func readText(_ url: URL) throws -> (String, Bool) {
        let h = try FileHandle(forReadingFrom: url)
        defer { try? h.close() }
        let limit = 2 * 1024 * 1024
        let data = try h.read(upToCount: limit + 1) ?? Data()
        let truncated = data.count > limit
        let body = truncated ? data.prefix(limit) : data
        let text = String(data: body, encoding: .utf8) ?? String(data: body, encoding: .isoLatin1) ?? ""
        return (text, truncated)
    }
}

// MARK: PDF, images, Quick Look

struct PDFKitView: UIViewRepresentable {
    let url: URL
    func makeUIView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.displayMode = .singlePageContinuous
        v.displayDirection = .vertical
        v.pageShadowsEnabled = false
        v.document = PDFDocument(url: url)
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {}
}

struct ZoomableImage: UIViewRepresentable {
    let image: UIImage

    final class Scroll: UIScrollView {
        let imageView = UIImageView()
        override func layoutSubviews() {
            super.layoutSubviews()
            if zoomScale == 1 { imageView.frame = bounds }
        }
    }
    final class Coordinator: NSObject, UIScrollViewDelegate {
        func viewForZooming(in scrollView: UIScrollView) -> UIView? { (scrollView as? Scroll)?.imageView }
        @objc func doubleTap(_ g: UITapGestureRecognizer) {
            guard let sv = g.view as? Scroll else { return }
            if sv.zoomScale > 1 { sv.setZoomScale(1, animated: true) }
            else {
                let p = g.location(in: sv.imageView), s: CGFloat = 3
                let size = CGSize(width: sv.bounds.width / s, height: sv.bounds.height / s)
                sv.zoom(to: CGRect(origin: CGPoint(x: p.x - size.width / 2, y: p.y - size.height / 2), size: size), animated: true)
            }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeUIView(context: Context) -> Scroll {
        let sv = Scroll()
        sv.delegate = context.coordinator
        sv.minimumZoomScale = 1; sv.maximumZoomScale = 6
        sv.showsHorizontalScrollIndicator = false; sv.showsVerticalScrollIndicator = false
        sv.imageView.image = image
        sv.imageView.contentMode = .scaleAspectFit
        sv.addSubview(sv.imageView)
        let t = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.doubleTap(_:)))
        t.numberOfTapsRequired = 2
        sv.addGestureRecognizer(t)
        return sv
    }
    func updateUIView(_ v: Scroll, context: Context) {}
}

struct QuickLookView: UIViewControllerRepresentable {
    let url: URL
    func makeCoordinator() -> Coordinator { Coordinator(url) }
    func makeUIViewController(context: Context) -> QLPreviewController {
        let c = QLPreviewController(); c.dataSource = context.coordinator; return c
    }
    func updateUIViewController(_ vc: QLPreviewController, context: Context) {}
    final class Coordinator: NSObject, QLPreviewControllerDataSource {
        let url: URL
        init(_ u: URL) { url = u }
        func numberOfPreviewItems(in c: QLPreviewController) -> Int { 1 }
        func previewController(_ c: QLPreviewController, previewItemAt i: Int) -> QLPreviewItem { url as NSURL }
    }
}

// MARK: text, code, Markdown

struct TextViewer: UIViewRepresentable {
    let text: String
    func makeUIView(context: Context) -> UITextView {
        let v = UITextView()
        v.isEditable = false
        v.isFindInteractionEnabled = true // the system Find bar: pull down or ⌘F
        v.font = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: .monospacedSystemFont(ofSize: 13, weight: .regular))
        v.adjustsFontForContentSizeCategory = true
        v.textContainerInset = UIEdgeInsets(top: 12, left: 12, bottom: 24, right: 12)
        v.alwaysBounceVertical = true
        v.backgroundColor = .systemBackground
        v.textColor = .label
        v.text = text
        return v
    }
    func updateUIView(_ v: UITextView, context: Context) {}
}

/// A small Markdown renderer: headings, lists, quotes, code blocks and inline styling. Not a full CommonMark engine.
struct MarkdownView: View {
    let text: String
    private struct Block: Identifiable { let id: Int; let kind: Kind; let text: String
        enum Kind { case h1, h2, h3, bullet, quote, code, rule, para } }
    private var blocks: [Block] {
        var out: [Block] = [], code: [String] = [], inCode = false, para: [String] = []
        func flush() { if !para.isEmpty { out.append(Block(id: out.count, kind: .para, text: para.joined(separator: "\n"))); para = [] } }
        for raw in text.split(separator: "\n", omittingEmptySubsequences: false).prefix(4000).map(String.init) {
            if raw.hasPrefix("```") {
                if inCode { out.append(Block(id: out.count, kind: .code, text: code.joined(separator: "\n"))); code = [] } else { flush() }
                inCode.toggle(); continue
            }
            if inCode { code.append(raw); continue }
            let t = raw.trimmingCharacters(in: .whitespaces)
            if t.isEmpty { flush() }
            else if t.hasPrefix("### ") { flush(); out.append(Block(id: out.count, kind: .h3, text: String(t.dropFirst(4)))) }
            else if t.hasPrefix("## ") { flush(); out.append(Block(id: out.count, kind: .h2, text: String(t.dropFirst(3)))) }
            else if t.hasPrefix("# ") { flush(); out.append(Block(id: out.count, kind: .h1, text: String(t.dropFirst(2)))) }
            else if t.hasPrefix("- ") || t.hasPrefix("* ") || t.hasPrefix("+ ") { flush(); out.append(Block(id: out.count, kind: .bullet, text: String(t.dropFirst(2)))) }
            else if t.hasPrefix("> ") { flush(); out.append(Block(id: out.count, kind: .quote, text: String(t.dropFirst(2)))) }
            else if t == "---" || t == "***" { flush(); out.append(Block(id: out.count, kind: .rule, text: "")) }
            else { para.append(t) }
        }
        if inCode { out.append(Block(id: out.count, kind: .code, text: code.joined(separator: "\n"))) }
        flush()
        return out
    }
    private func inline(_ s: String) -> AttributedString {
        (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
    }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                ForEach(blocks) { b in
                    switch b.kind {
                    case .h1: Text(inline(b.text)).font(.title.bold()).padding(.top, 8)
                    case .h2: Text(inline(b.text)).font(.title2.bold()).padding(.top, 6)
                    case .h3: Text(inline(b.text)).font(.title3.weight(.semibold))
                    case .bullet: HStack(alignment: .firstTextBaseline, spacing: 8) { Text("•"); Text(inline(b.text)) }
                    case .quote: Text(inline(b.text)).foregroundStyle(.secondary).padding(.leading, 12).overlay(alignment: .leading) { Rectangle().fill(Theme.primary.opacity(0.5)).frame(width: 3) }
                    case .code: Text(b.text).font(.system(.footnote, design: .monospaced)).padding(10).frame(maxWidth: .infinity, alignment: .leading).background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 8))
                    case .rule: Divider()
                    case .para: Text(inline(b.text))
                    }
                }
            }
            .textSelection(.enabled)
            .padding()
            .frame(maxWidth: 760, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
    }
}

// MARK: CSV

struct CSVTable {
    var rows: [[String]]
    var widths: [CGFloat]
    var truncated: Bool

    static let maxRows = 5000, maxCols = 60

    /// RFC 4180-style parsing: quoted fields, doubled quotes, newlines inside quotes. Picks `;` over `,` if the header looks that way.
    static func parse(_ text: String, tab: Bool) -> CSVTable {
        var delim: Character = tab ? "\t" : ","
        if !tab, let first = text.split(separator: "\n", maxSplits: 1).first, first.filter({ $0 == ";" }).count > first.filter({ $0 == "," }).count { delim = ";" }
        var rows: [[String]] = [], row: [String] = [], field = "", inQuotes = false, truncated = false
        var it = text.makeIterator(), pending: Character? = nil
        func next() -> Character? { if let p = pending { pending = nil; return p }; return it.next() }
        while let c = next() {
            if inQuotes {
                if c == "\"" { if let n = next() { if n == "\"" { field.append("\"") } else { inQuotes = false; pending = n } } else { inQuotes = false } }
                else { field.append(c) }
            } else if c == "\"" && field.isEmpty { inQuotes = true }
            else if c == delim { row.append(field); field = "" }
            else if c == "\n" || c == "\r\n" || c == "\r" {
                row.append(field); field = ""
                if !(row.count == 1 && row[0].isEmpty) { rows.append(Array(row.prefix(maxCols))) }
                row = []
                if rows.count >= maxRows { truncated = true; break }
            } else { field.append(c) }
        }
        if !truncated, !(row.isEmpty && field.isEmpty) { row.append(field); rows.append(Array(row.prefix(maxCols))) }
        let cols = rows.prefix(200).map(\.count).max() ?? 0
        var widths = [CGFloat](repeating: 56, count: cols)
        for r in rows.prefix(200) { for (i, v) in r.enumerated() where i < cols { widths[i] = max(widths[i], min(260, CGFloat(v.count) * 8 + 24)) } }
        return CSVTable(rows: rows, widths: widths, truncated: truncated)
    }
}

struct CSVView: View {
    let table: CSVTable
    private func cells(_ r: [String], header: Bool) -> some View {
        HStack(spacing: 0) {
            ForEach(0..<table.widths.count, id: \.self) { i in
                Text(i < r.count ? r[i] : "").font(header ? .footnote.bold() : .footnote).lineLimit(2).textSelection(.enabled)
                    .padding(.horizontal, 10).padding(.vertical, 8).frame(width: table.widths[i], alignment: .leading)
            }
        }
    }
    var body: some View {
        if table.rows.isEmpty { ContentUnavailableView("Empty file", systemImage: "tablecells") }
        else {
            ScrollView([.horizontal, .vertical]) {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    Section {
                        ForEach(1..<max(table.rows.count, 1), id: \.self) { i in
                            cells(table.rows[i], header: false).background(i % 2 == 0 ? Color(.secondarySystemBackground) : Color.clear)
                        }
                    } header: {
                        cells(table.rows[0], header: true).background(.bar).overlay(alignment: .bottom) { Divider() }
                    }
                }
            }
            .safeAreaInset(edge: .bottom) {
                Text("\(table.rows.count - 1) row\(table.rows.count == 2 ? "" : "s")\(table.truncated ? " (first \(CSVTable.maxRows))" : "")")
                    .font(.footnote).foregroundStyle(.secondary).padding(.horizontal, 14).padding(.vertical, 6).background(.regularMaterial, in: Capsule()).padding(.bottom, 6)
            }
        }
    }
}

// MARK: audio and video

/// Streams from the server with the bearer header. Access tokens last 15 minutes, so if playback fails (token expired
/// mid-stream), it fetches a fresh token and resumes where it was.
@MainActor
final class StreamingPlayer: ObservableObject {
    let player = AVPlayer()
    private let api: API
    private let path: String
    private var bag = Set<AnyCancellable>()
    private var retries = 0
    private var token = ""

    init(api: API, path: String) {
        self.api = api; self.path = path
        try? AVAudioSession.sharedInstance().setCategory(.playback)
        Task { await start(at: nil) }
    }

    private func start(at time: CMTime?) async {
        guard let t = try? await api.tokens.accessToken(stale: retries > 0 ? token : nil) else { return }
        token = t
        let asset = AVURLAsset(url: api.contentURL(path), options: ["AVURLAssetHTTPHeaderFieldsKey": ["Authorization": "Bearer \(t)"]])
        let item = AVPlayerItem(asset: asset)
        item.publisher(for: \.status).receive(on: DispatchQueue.main).sink { [weak self, weak item] st in
            guard let self, let item, st == .failed, self.retries < 3 else { return }
            self.retries += 1
            let at = self.player.currentTime()
            Task { await self.start(at: at) }
        }.store(in: &bag)
        player.replaceCurrentItem(with: item)
        if let time, time.isValid { await player.seek(to: time) }
        player.play()
    }

    func stop() { player.pause(); player.replaceCurrentItem(with: nil) }
}

struct MediaView: View {
    @StateObject var player: StreamingPlayer
    let name: String
    let isVideo: Bool
    init(player: StreamingPlayer, name: String, isVideo: Bool) { _player = StateObject(wrappedValue: player); self.name = name; self.isVideo = isVideo }
    var body: some View {
        ZStack {
            if !isVideo { Image(systemName: "waveform").font(.system(size: 72)).foregroundStyle(Theme.primary.opacity(0.7)) }
            VideoPlayer(player: player.player)
        }
        .onDisappear { player.stop() }
    }
}
