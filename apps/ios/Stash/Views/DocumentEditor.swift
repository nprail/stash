import SwiftUI
import WebKit

/// Owns the web view that hosts Stash's editor page and talks to it. The page is the same editor the web app uses,
/// so a document behaves identically everywhere; the app does all the networking and just hands it the content.
@MainActor
final class EditorController: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    weak var web: WKWebView?
    var onReady: (() -> Void)?
    var onChange: (() -> Void)?
    private let host: String?
    init(host: String?) { self.host = host }

    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        guard let d = m.body as? [String: Any], let t = d["type"] as? String else { return }
        if t == "ready" { onReady?() } else if t == "change" { onChange?() }
    }

    /// Only our own server's editor page may load in here; links never navigate the editor away.
    func webView(_ w: WKWebView, decidePolicyFor a: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard let u = a.request.url else { return .cancel }
        return (u.scheme == "about" || u.host == host) && a.navigationType != .linkActivated ? .allow : .cancel
    }

    private func js(_ s: String) -> String {
        (try? String(data: JSONEncoder().encode(s), encoding: .utf8)) ?? "\"\""
    }
    func load(_ html: String, plain: Bool, editable: Bool) {
        web?.evaluateJavaScript("window.stashEditor.load(\(js(html)), \(plain), \(editable))")
    }
    func html() async throws -> String {
        guard let w = web else { throw APIError(status: 0, code: "no_editor", message: "The editor isn't ready.") }
        return try await w.evaluateJavaScript("window.stashEditor.getHTML()") as? String ?? ""
    }
}

private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: WKScriptMessageHandler?
    init(_ t: WKScriptMessageHandler) { target = t }
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) { target?.userContentController(c, didReceive: m) }
}

struct EditorWebView: UIViewRepresentable {
    let url: URL
    let controller: EditorController
    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.userContentController.add(WeakHandler(controller), name: "stash")
        let w = WKWebView(frame: .zero, configuration: cfg)
        w.isOpaque = false
        w.backgroundColor = .clear
        w.scrollView.backgroundColor = .clear
        w.navigationDelegate = controller
        w.isInspectable = true
        controller.web = w
        w.load(URLRequest(url: url))
        return w
    }
    func updateUIView(_ w: WKWebView, context: Context) {}
}

/// Full-screen document editor for .txt, .md and .docx.
struct DocumentEditor: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let entry: Entry
    var onSaved: (() -> Void)? = nil

    private enum Phase { case loading, ready(OpenedDoc), failed(String) }
    @State private var phase: Phase = .loading
    @State private var controller: EditorController?
    @State private var dirty = false
    @State private var saving = false
    @State private var etag = ""
    @State private var lossyAcknowledged = false
    @State private var confirm: Confirm?
    @State private var message: String?
    @State private var savedFlash = false

    private enum Confirm: Identifiable { case lossy, conflict, discard; var id: Int { hashValue } }

    var body: some View {
        NavigationStack {
            ZStack {
                Color(.systemBackground).ignoresSafeArea()
                switch phase {
                case .loading: ProgressView().controlSize(.large)
                case .failed(let m):
                    ContentUnavailableView { Label("Couldn't open this document", systemImage: "exclamationmark.triangle") } description: { Text(m) } actions: { Button("Try Again") { Task { await open() } }.buttonStyle(.bordered) }
                case .ready(let doc):
                    VStack(spacing: 0) {
                        if doc.lossy { notice("This document has parts the editor can’t keep: \(doc.warnings.joined(separator: "; ")).", tint: Theme.warn) }
                        else if let n = doc.note, doc.writable { notice(n, tint: .secondary) }
                        if let controller, let base = app.serverURL {
                            EditorWebView(url: base.appendingPathComponent("embed.html"), controller: controller)
                        }
                    }
                }
            }
            .navigationTitle(entry.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(dirty ? "Cancel" : "Done") { if dirty { confirm = .discard } else { dismiss() } } }
                if case .ready(let doc) = phase {
                    ToolbarItem(placement: .primaryAction) {
                        if !doc.writable { Label("View only", systemImage: "lock.fill").labelStyle(.titleAndIcon).font(.footnote).foregroundStyle(.secondary) }
                        else if saving { ProgressView() }
                        else { Button(savedFlash && !dirty ? "Saved" : "Save") { Task { await save(doc) } }.disabled(!dirty).bold() }
                    }
                }
            }
            .overlay(alignment: .bottom) { if let m = message { Banner(text: m, systemImage: "exclamationmark.triangle.fill", tint: Theme.danger).onTapGesture { message = nil } } }
            .confirmationDialog(confirmTitle, isPresented: Binding(get: { confirm != nil }, set: { if !$0 { confirm = nil } }), titleVisibility: .visible) {
                switch confirm {
                case .lossy:
                    Button("Save a Copy") { Task { if case .ready(let d) = phase { await save(d, copy: true) } } }
                    Button("Overwrite Original", role: .destructive) { lossyAcknowledged = true; Task { if case .ready(let d) = phase { await save(d) } } }
                case .conflict:
                    Button("Save a Copy") { Task { if case .ready(let d) = phase { await save(d, copy: true) } } }
                    Button("Overwrite", role: .destructive) { Task { if case .ready(let d) = phase { await save(d, force: true) } } }
                case .discard:
                    Button("Discard Changes", role: .destructive) { dismiss() }
                case nil: EmptyView()
                }
            } message: { Text(confirmMessage) }
        }
        .interactiveDismissDisabled(dirty)
        .task { await open() }
    }

    private func notice(_ text: String, tint: Color) -> some View {
        Label(text, systemImage: tint == .secondary ? "info.circle" : "exclamationmark.triangle.fill").font(.footnote).foregroundStyle(tint)
            .padding(.horizontal, 14).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading).background(.bar)
    }

    private var confirmTitle: String {
        switch confirm { case .lossy: "Saving will drop some content"; case .conflict: "This document changed"; case .discard: "Discard your changes?"; case nil: "" }
    }
    private var confirmMessage: String {
        switch confirm {
        case .lossy: if case .ready(let d) = phase { "The editor can’t keep: \(d.warnings.joined(separator: "; ")). Overwriting replaces the original with the simplified version; a copy leaves it untouched." } else { "" }
        case .conflict: "It was changed after you opened it, by someone else or another app. Overwrite their version, or save yours as a separate copy."
        case .discard: "Your edits to this document haven't been saved."
        case nil: ""
        }
    }

    private func open() async {
        guard let api = app.api else { return }
        phase = .loading; dirty = false
        do {
            let doc: OpenedDoc = try await api.get("/docs/open", query: ["path": entry.path])
            etag = doc.etag
            let c = EditorController(host: app.serverURL?.host)
            c.onChange = { dirty = true; savedFlash = false }
            c.onReady = { [weak c] in c?.load(doc.html, plain: doc.format == "txt", editable: doc.writable) }
            controller = c
            phase = .ready(doc)
        } catch is CancellationError {} catch { phase = .failed(error.localizedDescription) }
    }

    private func save(_ doc: OpenedDoc, force: Bool = false, copy: Bool = false) async {
        guard let api = app.api, let controller, !saving else { return }
        if doc.lossy && !lossyAcknowledged && !copy { confirm = .lossy; return }
        saving = true; message = nil
        defer { saving = false }
        do {
            let html = try await controller.html()
            var body: [String: Any] = ["html": html, "etag": etag]
            if force { body["force"] = true }
            if copy { body["copy"] = true }
            let data = try await api.raw("PUT", "/docs/save", query: ["path": doc.path], body: body)
            let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase
            let saved = try d.decode(SavedDoc.self, from: data)
            if saved.copy { onSaved?(); dismiss(); return }
            etag = saved.etag; dirty = false; savedFlash = true
            onSaved?()
        } catch let e as APIError where e.status == 409 && e.code == "conflict" {
            confirm = .conflict
        } catch { message = error.localizedDescription }
    }
}
