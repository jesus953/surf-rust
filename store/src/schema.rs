//! Esquema de la base de datos `surf-0-01.sqlite` de Surf 0.5.18 (`user_version = 2`), copiado tal cual de
//! un perfil real. Solo se usa para crear un perfil vacío ([`crate::Store::open_or_create`]); un perfil
//! existente nunca se migra ni se toca su esquema.

/// `PRAGMA user_version` de la base de datos de Surf 0.5.18.
pub const USER_VERSION: i64 = 2;

/// Sentencias `CREATE` del esquema, en el orden en que las creó Surf.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS resources (
    id TEXT PRIMARY KEY,
    resource_path TEXT NOT NULL,
    resource_type TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS resource_tags (
    id TEXT PRIMARY KEY,
    resource_id TEXT NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
    tag_name TEXT NOT NULL,
    tag_value TEXT NOT NULL,
    UNIQUE (resource_id, tag_name, tag_value)
);
CREATE TABLE IF NOT EXISTS history_entries (
    id TEXT PRIMARY KEY,
    entry_type TEXT NOT NULL,
    url TEXT,
    title TEXT,
    search_query TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS embedding_resources (
    resource_id TEXT NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
    embedding_type TEXT NOT NULL,
    content_id INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS embedding_resources_resource_id_index ON embedding_resources(resource_id);
CREATE INDEX IF NOT EXISTS embedding_resources_content_id_index ON embedding_resources(content_id);
CREATE VIRTUAL TABLE IF NOT EXISTS resource_metadata USING fts5(
    id UNINDEXED,
    resource_id UNINDEXED,
    name,
    source_uri,
    alt,
    user_context,
    tokenize="trigram"
);
CREATE VIRTUAL TABLE IF NOT EXISTS resource_text_content USING fts5(
    id UNINDEXED,
    resource_id UNINDEXED,
    content,
    content_type,
    metadata,
    tokenize="trigram"
);
CREATE TABLE IF NOT EXISTS ai_sessions (
    id TEXT PRIMARY KEY,
    system_prompt TEXT NOT NULL DEFAULT '',
    title TEXT NOT NULL DEFAULT '',
    created_at TEXT DEFAULT NULL,
    updated_at TEXT DEFAULT NULL
);
CREATE TABLE IF NOT EXISTS ai_session_messages (
    ai_session_id TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    sources BLOB NOT NULL,
    created_at TEXT NOT NULL,
    msg_type TEXT NOT NULL DEFAULT 'text',
    truncatable INTEGER NOT NULL DEFAULT 0,
    is_context INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS spaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS space_entries (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    resource_id TEXT NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    manually_added INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_entries_urls ON history_entries(url);
CREATE TABLE IF NOT EXISTS resource_content_hashes (
    resource_id TEXT PRIMARY KEY REFERENCES resources(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS post_processing_jobs (
    id TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    resource_id TEXT NOT NULL REFERENCES resources(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL,
    state TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS apps (
    id TEXT PRIMARY KEY,
    name TEXT,
    icon TEXT,
    meta TEXT,
    app_type TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(name, app_type)
);
CREATE TABLE IF NOT EXISTS sub_space_entries (
    id TEXT PRIMARY KEY,
    parent_space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    child_space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    manually_added INTEGER NOT NULL DEFAULT 1,
    UNIQUE(parent_space_id, child_space_id)
);
"#;

/// Tablas que deben existir para aceptar una base de datos como perfil de Surf.
pub const REQUIRED_TABLES: &[&str] = &[
    "resources",
    "resource_tags",
    "resource_metadata",
    "resource_text_content",
    "history_entries",
    "spaces",
    "space_entries",
    "sub_space_entries",
    "ai_sessions",
    "ai_session_messages",
    "resource_content_hashes",
    "post_processing_jobs",
];
