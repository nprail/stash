import QuickLook
import SwiftUI
import UIKit

enum Fmt {
    static func size(_ b: Int64) -> String { ByteCountFormatter.string(fromByteCount: b, countStyle: .file) }
    static func date(_ d: Date) -> String {
        if Calendar.current.isDateInToday(d) { return d.formatted(date: .omitted, time: .shortened) }
        return d.formatted(date: .abbreviated, time: .omitted)
    }
    static func subtitle(_ e: Entry) -> String {
        if e.mtime == 0 { return e.isDir ? "Drive" : size(e.size) }
        return e.isDir ? date(e.date) : "\(size(e.size)) · \(date(e.date))"
    }
}

extension Entry {
    var isImage: Bool { mime?.hasPrefix("image/") == true }
    var isVideo: Bool { mime?.hasPrefix("video/") == true }
    var hasThumb: Bool { !isDir && (isImage || isVideo) && ext != "svg" }

    var symbol: (name: String, color: Color) {
        if isDir { return (path.split(separator: "/").count <= 1 ? "externaldrive.fill" : "folder.fill", Theme.primary) }
        switch ext?.lowercased() ?? "" {
        case "pdf": return ("doc.richtext.fill", .red)
        case "doc", "docx", "odt", "rtf", "pages": return ("doc.text.fill", .blue)
        case "xls", "xlsx", "csv", "ods", "numbers": return ("tablecells.fill", .green)
        case "ppt", "pptx", "key", "odp": return ("rectangle.on.rectangle.angled.fill", .orange)
        case "zip", "gz", "tar", "7z", "rar", "tgz": return ("archivebox.fill", .brown)
        case "md", "txt", "log": return ("doc.plaintext.fill", .secondary)
        case "swift", "js", "ts", "tsx", "py", "rs", "go", "c", "h", "cpp", "java", "json", "yml", "yaml", "toml", "html", "css", "sh", "rb":
            return ("chevron.left.forwardslash.chevron.right", Theme.teal)
        default: break
        }
        if isImage { return ("photo.fill", Theme.teal) }
        if isVideo { return ("play.rectangle.fill", .purple) }
        if mime?.hasPrefix("audio/") == true { return ("waveform", .pink) }
        return ("doc.fill", .secondary)
    }
}

/// Thumbnail loaded with the bearer token (AsyncImage can't send headers), cached in memory.
struct Thumb: View {
    @Environment(AppModel.self) private var model
    let entry: Entry
    var side: CGFloat = 44
    @State private var image: UIImage?
    private static let cache = NSCache<NSString, UIImage>()

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                let s = entry.symbol
                Image(systemName: s.name).font(.system(size: side * 0.5)).foregroundStyle(s.color)
            }
        }
        .frame(width: side, height: side)
        .background(entry.hasThumb ? Color(.secondarySystemFill) : Color.clear)
        .clipShape(RoundedRectangle(cornerRadius: side * 0.22, style: .continuous))
        .task(id: entry.path + "\(entry.mtime)") {
            guard entry.hasThumb, let api = model.api else { return }
            let w = side > 80 ? 400 : 160
            let key = "\(entry.path)|\(entry.mtime)|\(w)" as NSString
            if let c = Self.cache.object(forKey: key) { image = c; return }
            if let d = try? await api.data("/files/thumb", query: ["path": entry.path, "w": String(w)]), let img = UIImage(data: d) {
                Self.cache.setObject(img, forKey: key); image = img
            }
        }
    }
}

struct EntryRow: View {
    let entry: Entry
    var body: some View {
        HStack(spacing: 12) {
            Thumb(entry: entry)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name).lineLimit(2).font(.body)
                Text(Fmt.subtitle(entry)).font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }
}

struct ShareSheet: UIViewControllerRepresentable {
    let items: [Any]
    func makeUIViewController(context: Context) -> UIActivityViewController { UIActivityViewController(activityItems: items, applicationActivities: nil) }
    func updateUIViewController(_ vc: UIActivityViewController, context: Context) {}
}

struct Banner: View {
    let text: String
    var systemImage = "info.circle.fill"
    var tint: Color = Theme.primary
    var body: some View {
        Label(text, systemImage: systemImage)
            .font(.subheadline.weight(.medium))
            .padding(.horizontal, 14).padding(.vertical, 10)
            .background(.regularMaterial, in: Capsule())
            .overlay(Capsule().stroke(tint.opacity(0.3)))
            .shadow(color: .black.opacity(0.12), radius: 8, y: 2)
            .padding(.bottom, 8)
    }
}

/// Opens a file in the in-app viewer (PDF, images, text, CSV, Markdown, media; Quick Look for the rest).
@Observable @MainActor
final class Opener {
    var viewing: Entry?
    var editing: Entry?
    var busy: String?
    var error: String?

    func open(_ entry: Entry, api: API?) { viewing = entry }
    func edit(_ entry: Entry) { editing = entry }
}

private struct FileViewerModifier: ViewModifier {
    @Bindable var opener: Opener
    func body(content: Content) -> some View {
        content
            .fullScreenCover(item: $opener.viewing) { FileViewer(entry: $0) }
            .fullScreenCover(item: $opener.editing) { DocumentEditor(entry: $0) }
    }
}
extension View { func fileViewer(_ opener: Opener) -> some View { modifier(FileViewerModifier(opener: opener)) } }
