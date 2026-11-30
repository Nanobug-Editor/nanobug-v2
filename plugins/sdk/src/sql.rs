//! SQL dialect identities shared by the host router and the unified language plugin.

/// Manifest ID of the unified SQL package.
pub const PACKAGE_ID: &str = "sql";
/// Document dialect with no dialect-specific configuration.
pub const GENERIC: &str = "generic";

/// One dialect's stable command ID, display name and dedicated file suffixes.
pub struct Dialect {
    /// ID shared with the previous dialect package and saved project settings.
    pub id: &'static str,
    /// Name displayed in the editor's status area.
    pub name: &'static str,
    /// Suffixes that identify this dialect without configuration.
    pub extensions: &'static [&'static str],
}

/// Dialects supported by the SQL package, sorted by ID.
pub const DIALECTS: &[Dialect] = &[
    Dialect {
        id: "access-sql",
        name: "Access SQL",
        extensions: &[],
    },
    Dialect {
        id: "clickhouse",
        name: "ClickHouse",
        extensions: &[],
    },
    Dialect {
        id: "databricks-sql",
        name: "Databricks SQL",
        extensions: &[],
    },
    Dialect {
        id: "db2",
        name: "IBM Db2",
        extensions: &["db2"],
    },
    Dialect {
        id: "duckdb",
        name: "DuckDB",
        extensions: &[],
    },
    Dialect {
        id: "googlesql",
        name: "GoogleSQL",
        extensions: &["bqsql"],
    },
    Dialect {
        id: "h2",
        name: "H2",
        extensions: &[],
    },
    Dialect {
        id: "mariadb",
        name: "MariaDB",
        extensions: &[],
    },
    Dialect {
        id: "mysql",
        name: "MySQL",
        extensions: &[],
    },
    Dialect {
        id: "oracle-sql",
        name: "Oracle SQL",
        extensions: &["pls", "plsql", "pks", "pkb"],
    },
    Dialect {
        id: "postgresql",
        name: "PostgreSQL",
        extensions: &["pgsql", "psql"],
    },
    Dialect {
        id: "snowflake",
        name: "Snowflake",
        extensions: &[],
    },
    Dialect {
        id: "sqlite",
        name: "SQLite",
        extensions: &[],
    },
    Dialect {
        id: "tsql",
        name: "T-SQL",
        extensions: &["tsql"],
    },
];

/// Look up a dialect by its saved `id`.
pub fn dialect(id: &str) -> Option<&'static Dialect> {
    DIALECTS
        .binary_search_by_key(&id, |dialect| dialect.id)
        .ok()
        .map(|index| &DIALECTS[index])
}

/// Resolve a dedicated `extension` without considering the shared `.sql` suffix.
pub fn dedicated(extension: &str) -> Option<&'static Dialect> {
    DIALECTS.iter().find(|dialect| {
        dialect
            .extensions
            .iter()
            .any(|suffix| suffix.eq_ignore_ascii_case(extension))
    })
}
