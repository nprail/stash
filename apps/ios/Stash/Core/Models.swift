import Foundation

struct Entry: Codable, Identifiable, Hashable {
    let id: Int
    let name: String
    let path: String
    let isDir: Bool
    let size: Int64
    let mtime: Int64
    let mime: String?
    let ext: String?
    let access: String
    var canWrite: Bool { access == "write" }
    var date: Date { Date(timeIntervalSince1970: TimeInterval(mtime)) }
}

struct Listing: Codable {
    let path: String
    let name: String
    let access: String
    let readOnly: Bool
    let items: [Entry]
    let nextCursor: String?
    let total: Int
    var canWrite: Bool { access == "write" }
}

struct Drive: Codable, Identifiable, Hashable {
    let name: String
    let path: String
    let readOnly: Bool
    let access: String
    var id: String { path }
}
struct DrivesResponse: Codable { let drives: [Drive] }

struct Me: Codable {
    struct User: Codable { let id: Int; let name: String; let role: String; let totpEnabled: Bool; let passkeys: Int? }
    let user: User
    let ai: AIStatus?
    struct AIStatus: Codable { let enabled: Bool? }
}

struct TokenPair: Codable {
    let accessToken: String
    let refreshToken: String
    let expiresIn: Int
    let refreshExpiresIn: Int
}

struct Seg: Codable, Hashable { let t: String; let h: Bool }

struct Hit: Codable, Identifiable, Hashable {
    let id: Int
    let name: String
    let path: String
    let isDir: Bool
    let size: Int64
    let mtime: Int64
    let mime: String?
    let ext: String?
    let access: String
    let kind: String
    let loc: String?
    let snippet: [Seg]?
    var entry: Entry { Entry(id: id, name: name, path: path, isDir: isDir, size: size, mtime: mtime, mime: mime, ext: ext, access: access) }
}
struct SearchResponse: Codable { let hits: [Hit]; let semantic: Bool? }

struct RecentResponse: Codable { let items: [Entry] }

struct TrashItem: Codable, Identifiable, Hashable {
    let id: Int
    let name: String
    let originalPath: String
    let isDir: Bool
    let size: Int64
    let trashedAt: Int64
}
struct TrashResponse: Codable { let items: [TrashItem]; let retentionDays: Int? }

struct ShareItem: Codable, Identifiable, Hashable {
    let id: Int
    let token: String
    let path: String?
    let mode: String?
    let expiresAt: Int64?
    let views: Int?
    let downloads: Int?
}
struct ShareList: Codable { let items: [ShareItem] }
struct NewShareResponse: Codable { let token: String; let urlPath: String; let mode: String; let expiresAt: Int64? }

// MARK: documents

struct OpenedDoc: Codable {
    let path: String
    let name: String
    let format: String
    let html: String
    let writable: Bool
    let lossy: Bool
    let warnings: [String]
    let note: String?
    let etag: String
}
struct SavedDoc: Codable { let path: String; let name: String; let etag: String; let copy: Bool }

extension Entry {
    /// The files the built-in editor opens: .txt, .md and .docx.
    var isEditable: Bool { !isDir && ["txt", "text", "md", "markdown", "docx"].contains((ext ?? "").lowercased()) }
}

// MARK: sharing with people

struct Person: Codable, Hashable, Identifiable { let id: Int; let name: String }
struct UserShare: Codable, Identifiable, Hashable {
    let id: Int
    let path: String
    let name: String
    let isDir: Bool
    let size: Int64
    let mtime: Int64
    let mime: String?
    let ext: String?
    let level: String
    let effective: String
    let createdAt: Int64
    let owner: Person
    let user: Person
    var asEntry: Entry { Entry(id: id, name: name, path: path, isDir: isDir, size: size, mtime: mtime, mime: mime, ext: ext, access: effective) }
}
struct UserShares: Codable { let withMe: [UserShare]; let byMe: [UserShare] }
struct Directory: Codable { let users: [Person] }
