use crate::util::hex;
use std::path::{Path, PathBuf};

use fileid_sqlite::Connection;

use crate::pipeline::discovery::FileKind;
use crate::pipeline::restructure::{FileForClassify, PlannedIdentity};

macro_rules! plan_files_select {
    () => {
        "SELECT
   f.id, f.path_text, f.kind, f.modified_at, f.created_at,
   f.location_lat, f.location_lon, f.has_text,
   (SELECT GROUP_CONCAT(name, char(31))
      FROM (SELECT DISTINCT p.name
              FROM persons p
              JOIN face_prints fp ON fp.person_id = p.id
             WHERE fp.file_id = f.id
               AND p.name IS NOT NULL AND TRIM(p.name) <> ''
             ORDER BY p.name)) AS names,
   (SELECT COUNT(*) FROM face_prints fp
     WHERE fp.file_id = f.id AND COALESCE(fp.excluded, 0) = 0) AS face_count,
   (SELECT COUNT(*) FROM face_prints fp
      JOIN persons p ON p.id = fp.person_id
     WHERE fp.file_id = f.id
       AND p.name IS NOT NULL AND TRIM(p.name) <> '') AS named_face_count,
   (SELECT COUNT(DISTINCT fp.person_id) FROM face_prints fp
      JOIN persons p ON p.id = fp.person_id
     WHERE fp.file_id = f.id
       AND p.name IS NOT NULL AND TRIM(p.name) <> '') AS named_person_count,
   f.vlm_proposed_name, f.content_hash, f.size_bytes, f.file_ref
 FROM files f
 WHERE f.failed = 0
   AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
        OR (f.path_text COLLATE NOCASE >= ?2 AND f.path_text COLLATE NOCASE < ?3))
"
    };
}

macro_rules! plan_files_select_with_has_faces {
    () => {
        "SELECT
   f.id, f.path_text, f.kind, f.modified_at, f.created_at,
   f.location_lat, f.location_lon, f.has_text,
   CASE WHEN f.has_faces = 1 THEN
     (SELECT GROUP_CONCAT(name, char(31))
        FROM (SELECT DISTINCT p.name
                FROM persons p
                JOIN face_prints fp ON fp.person_id = p.id
               WHERE fp.file_id = f.id
                 AND p.name IS NOT NULL AND TRIM(p.name) <> ''
               ORDER BY p.name))
   ELSE NULL END AS names,
   CASE WHEN f.has_faces = 1 THEN
     (SELECT COUNT(*) FROM face_prints fp
       WHERE fp.file_id = f.id AND COALESCE(fp.excluded, 0) = 0)
   ELSE 0 END AS face_count,
   CASE WHEN f.has_faces = 1 THEN
     (SELECT COUNT(*) FROM face_prints fp
        JOIN persons p ON p.id = fp.person_id
       WHERE fp.file_id = f.id
         AND p.name IS NOT NULL AND TRIM(p.name) <> '')
   ELSE 0 END AS named_face_count,
   CASE WHEN f.has_faces = 1 THEN
     (SELECT COUNT(DISTINCT fp.person_id) FROM face_prints fp
        JOIN persons p ON p.id = fp.person_id
       WHERE fp.file_id = f.id
         AND p.name IS NOT NULL AND TRIM(p.name) <> '')
   ELSE 0 END AS named_person_count,
   f.vlm_proposed_name, f.content_hash, f.size_bytes, f.file_ref
 FROM files f
 WHERE f.failed = 0
   AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
        OR (f.path_text COLLATE NOCASE >= ?2 AND f.path_text COLLATE NOCASE < ?3))
"
    };
}

macro_rules! plan_files_select_no_faces {
    () => {
        "SELECT
   f.id, f.path_text, f.kind, f.modified_at, f.created_at,
   f.location_lat, f.location_lon, f.has_text,
   NULL AS names,
   0 AS face_count,
   0 AS named_face_count,
   0 AS named_person_count,
   f.vlm_proposed_name, f.content_hash, f.size_bytes, f.file_ref
 FROM files f
 WHERE f.failed = 0
   AND (?1 = '' OR f.path_text COLLATE NOCASE = ?1
        OR (f.path_text COLLATE NOCASE >= ?2 AND f.path_text COLLATE NOCASE < ?3))
"
    };
}

/// Person names come from a deduped, ordered correlated subquery, NOT `GROUP_CONCAT(DISTINCT p.name, char(31))` (SQLite
/// rejects it: "DISTINCT aggregates must have exactly one argument"). `names` (column 8) is char(31)-separated; only an
/// unambiguous single-person result enables the People rule so group photos are not filed under an arbitrary name. Bind
/// `(root, prefix, upper)` from [`plan_root_bounds`]; an empty root selects every active file.
pub const PLAN_FILES_SQL: &str = concat!(plan_files_select!(), " ORDER BY f.id");

/// Also binds `?4` (last id) and `?5` (limit).
pub const PLAN_FILES_PAGE_SQL: &str = concat!(plan_files_select!(), "   AND f.id > ?4\n ORDER BY f.id\n LIMIT ?5");

/// Same as [`PLAN_FILES_SQL`], skipping the four `face_prints`/`persons` subqueries when `f.has_faces = 0`.
pub const PLAN_FILES_FAST_SQL: &str = concat!(plan_files_select_with_has_faces!(), " ORDER BY f.id");

/// Same as [`PLAN_FILES_PAGE_SQL`], skipping the four `face_prints`/`persons` subqueries when `f.has_faces = 0`.
pub const PLAN_FILES_PAGE_FAST_SQL: &str =
    concat!(plan_files_select_with_has_faces!(), "   AND f.id > ?4\n ORDER BY f.id\n LIMIT ?5");

/// Same as [`PLAN_FILES_SQL`], when `face_prints` is empty so no file can have faces.
pub const PLAN_FILES_NO_FACES_SQL: &str = concat!(plan_files_select_no_faces!(), " ORDER BY f.id");

/// Same as [`PLAN_FILES_PAGE_SQL`], when `face_prints` is empty so no file can have faces.
pub const PLAN_FILES_PAGE_NO_FACES_SQL: &str =
    concat!(plan_files_select_no_faces!(), "   AND f.id > ?4\n ORDER BY f.id\n LIMIT ?5");

#[derive(Clone, Copy)]
enum FaceQueryMode {
    NoFaces,
    HasFacesGuard,
    FullSubqueries,
}

fn face_query_mode(conn: &Connection) -> FaceQueryMode {
    let no_faces = conn
        .query_row("SELECT NOT EXISTS(SELECT 1 FROM face_prints)", [], |row| row.get::<_, bool>(0))
        .unwrap_or(false);
    if no_faces {
        return FaceQueryMode::NoFaces;
    }
    let has_col = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('files') WHERE name = 'has_faces')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap_or(false);
    if !has_col {
        return FaceQueryMode::FullSubqueries;
    }
    let all_flagged = conn
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM face_prints fp JOIN files f ON f.id = fp.file_id WHERE f.has_faces = 0)",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap_or(false);
    if all_flagged {
        FaceQueryMode::HasFacesGuard
    } else {
        FaceQueryMode::FullSubqueries
    }
}

/// Picks the fastest [`PLAN_FILES_SQL`] variant valid for `conn`: zero subqueries when `face_prints` is empty,
/// `CASE WHEN f.has_faces = 1` when `has_faces` is consistent, or the unguarded fallback for minimal test schemas.
pub fn plan_files_sql(conn: &Connection) -> &'static str {
    match face_query_mode(conn) {
        FaceQueryMode::NoFaces => PLAN_FILES_NO_FACES_SQL,
        FaceQueryMode::HasFacesGuard => PLAN_FILES_FAST_SQL,
        FaceQueryMode::FullSubqueries => PLAN_FILES_SQL,
    }
}

/// Paged counterpart of [`plan_files_sql`].
pub fn plan_files_page_sql(conn: &Connection) -> &'static str {
    match face_query_mode(conn) {
        FaceQueryMode::NoFaces => PLAN_FILES_PAGE_NO_FACES_SQL,
        FaceQueryMode::HasFacesGuard => PLAN_FILES_PAGE_FAST_SQL,
        FaceQueryMode::FullSubqueries => PLAN_FILES_PAGE_SQL,
    }
}

/// Ids follow the order a scan finishes files, and the planner's clustering, tie-breaks and collision suffixes follow
/// the order it is given, so it is given path order. Sorted here rather than in SQL: walking the path index reads the
/// table in random order and cost more than this sort.
pub fn into_path_order(files: &mut [FileForClassify]) {
    crate::util::sort::sort_by(files, |a, b| a.source.as_os_str().as_encoded_bytes().cmp(b.source.as_os_str().as_encoded_bytes()));
}

pub fn plan_root_bounds(root: &str) -> (String, String, String) {
    // Take the separator from the ORIGINAL root: a trimmed drive root like "C:" has no backslash left and would build a
    // "/"-based prefix matching no stored path.
    let separator = if root.contains('\\') { '\\' } else { '/' };
    let root = root.trim_end_matches(['/', '\\']).to_string();
    let prefix = format!("{root}{separator}");
    let mut bytes = prefix.as_bytes().to_vec();
    for index in (0..bytes.len()).rev() {
        if bytes[index] != u8::MAX {
            bytes[index] += 1;
            bytes.truncate(index + 1);
            return (root, prefix, String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    (root, prefix, "\u{10ffff}".into())
}

fn single_person_name(names: Option<&str>) -> Option<String> {
    let mut names = names
        .into_iter()
        .flat_map(|names| names.split('\x1F'))
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let name = names.next()?.to_string();
    names.next().is_none().then_some(name)
}

pub fn unambiguous_person_name(
    names: Option<&str>,
    face_count: i64,
    named_face_count: i64,
    named_person_count: i64,
) -> Option<String> {
    (face_count > 0 && face_count == named_face_count && named_person_count == 1)
        .then(|| single_person_name(names))
        .flatten()
}

pub fn plan_row_to_file(row: &fileid_sqlite::Row<'_>) -> fileid_sqlite::Result<FileForClassify> {
    let kind: String = row.get(2)?;
    let names: Option<String> = row.get(8)?;
    let person_name = unambiguous_person_name(
        names.as_deref(),
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    );
    let modified_at = row.get::<_, Option<f64>>(3)?.unwrap_or(0.0);
    Ok(FileForClassify {
        file_id: row.get(0)?,
        source: PathBuf::from(row.get::<_, String>(1)?),
        kind: FileKind::from_db_str(&kind),
        modified_unix: modified_at,
        created_unix: row.get(4)?,
        person_name,
        location_lat: row.get(5)?,
        location_lon: row.get(6)?,
        has_text: row.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
        vlm_proposed: row.get(12)?,
        identity: Some(PlannedIdentity {
            content_hash: row.get::<_, Option<Vec<u8>>>(13)?.map(hex::encode),
            size_bytes: row.get::<_, Option<u64>>(14)?.unwrap_or(0),
            file_ref: row.get::<_, Option<u64>>(15)?,
            modified_at,
        }),
    })
}

/// `None` when the library is empty. The component prefix of a sorted set's first and last members bounds every member,
/// so only two rows are read. When that shared folder sits inside a scanned library root, the root is the answer, so a
/// library already organized under its root plans no moves.
pub fn library_root(conn: &Connection) -> fileid_sqlite::Result<Option<(PathBuf, i64)>> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM files WHERE failed = 0", [], |row| row.get(0))?;
    if count == 0 {
        return Ok(None);
    }
    let edge = |order: &str| -> fileid_sqlite::Result<PathBuf> {
        conn.query_row(
            &format!("SELECT path_text FROM files WHERE failed = 0 ORDER BY path_text {order} LIMIT 1"),
            [],
            |row| row.get::<_, String>(0).map(PathBuf::from),
        )
    };
    let (first, last) = (edge("ASC")?, edge("DESC")?);
    let parents = [&first, &last].map(|path| path.parent().unwrap_or(path).components().collect::<Vec<_>>());
    let shared = parents[0].iter().zip(&parents[1]).take_while(|(a, b)| a == b).count();
    let shared_folder: PathBuf = parents[0][..shared].iter().map(|part| part.as_os_str()).collect();
    Ok(Some((enclosing_scan_root(conn, &shared_folder)?.unwrap_or(shared_folder), count)))
}

fn enclosing_scan_root(conn: &Connection, folder: &Path) -> fileid_sqlite::Result<Option<PathBuf>> {
    let mut stmt = conn.prepare("SELECT path FROM library_roots WHERE enabled = 1")?;
    let roots = stmt.query_map([], |row| row.get::<_, String>(0))?.collect::<fileid_sqlite::Result<Vec<_>>>()?;
    Ok(roots
        .into_iter()
        .map(PathBuf::from)
        .filter(|root| folder.starts_with(root))
        .max_by_key(|root| root.components().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(conn: &Connection, path: &str) {
        conn.execute(
            "INSERT INTO files (path_text, path_hash, size_bytes, scanned_at, kind, extension) \
             VALUES (?1, 0, 1, 0, 'image', 'jpg')",
            [path],
        )
        .unwrap();
    }

    #[test]
    fn library_root_is_the_shared_parent_folder() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::apply(&conn).unwrap();
        assert!(library_root(&conn).unwrap().is_none());
        insert(&conn, "/home/u/Pictures/2021/a.jpg");
        assert_eq!(library_root(&conn).unwrap().unwrap(), (PathBuf::from("/home/u/Pictures/2021"), 1));
        insert(&conn, "/home/u/Pictures/2022/b.jpg");
        insert(&conn, "/home/u/Pictures/2021b/c.jpg");
        assert_eq!(library_root(&conn).unwrap().unwrap().0, PathBuf::from("/home/u/Pictures"));
        insert(&conn, "/opt/x.jpg");
        let (root, count) = library_root(&conn).unwrap().unwrap();
        assert_eq!((root.as_path(), count), (Path::new("/"), 4));
    }

    #[test]
    fn library_root_is_the_scanned_folder_when_every_file_sits_deeper_inside_it() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::apply(&conn).unwrap();
        insert(&conn, "/lib/Photos/2026/November/a.jpg");
        insert(&conn, "/lib/Photos/2026/November/b.jpg");
        assert_eq!(library_root(&conn).unwrap().unwrap().0, PathBuf::from("/lib/Photos/2026/November"));
        conn.execute("INSERT INTO library_roots(path,display,added_at) VALUES('/lib','/lib',1)", []).unwrap();
        conn.execute("INSERT INTO library_roots(path,display,added_at) VALUES('/elsewhere','/elsewhere',1)", []).unwrap();
        assert_eq!(library_root(&conn).unwrap().unwrap().0, PathBuf::from("/lib"));
    }

    #[test]
    fn plan_row_maps_kind_and_unambiguous_person() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::apply(&conn).unwrap();
        insert(&conn, "/lib/a.jpg");
        let (root, prefix, upper) = plan_root_bounds("");
        let files = conn
            .prepare(PLAN_FILES_SQL)
            .unwrap()
            .query_map(fileid_sqlite::params![root, prefix, upper], plan_row_to_file)
            .unwrap()
            .collect::<fileid_sqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].kind, FileKind::Image);
        assert!(files[0].person_name.is_none());
    }

    #[test]
    fn fast_plan_queries_match_full_subqueries() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::apply(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, has_faces) VALUES
                (1, '/lib/no_face.jpg', 1, 1, 0, 'image', 'jpg', 0),
                (2, '/lib/ada.jpg', 2, 1, 0, 'image', 'jpg', 1),
                (3, '/lib/group.jpg', 3, 1, 0, 'image', 'jpg', 1),
                (4, '/lib/unnamed.jpg', 4, 1, 0, 'image', 'jpg', 1);
             INSERT INTO persons (id, name, file_count, created_at) VALUES
                (10, 'Ada', 1, 0),
                (20, 'Grace', 1, 0);
             INSERT INTO face_prints (id, file_id, person_id, print_data, bbox) VALUES
                (1, 2, 10, X'00', '{}'),
                (2, 3, 10, X'00', '{}'),
                (3, 3, 20, X'00', '{}'),
                (4, 4, NULL, X'00', '{}');",
        )
        .unwrap();
        assert_eq!(plan_files_sql(&conn), PLAN_FILES_FAST_SQL);
        assert_eq!(plan_files_page_sql(&conn), PLAN_FILES_PAGE_FAST_SQL);

        let (root, prefix, upper) = plan_root_bounds("");
        let full: Vec<_> = conn
            .prepare(PLAN_FILES_SQL)
            .unwrap()
            .query_map(fileid_sqlite::params![root, prefix, upper], plan_row_to_file)
            .unwrap()
            .collect::<fileid_sqlite::Result<Vec<_>>>()
            .unwrap();
        let fast: Vec<_> = conn
            .prepare(PLAN_FILES_FAST_SQL)
            .unwrap()
            .query_map(fileid_sqlite::params![root, prefix, upper], plan_row_to_file)
            .unwrap()
            .collect::<fileid_sqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(fast.len(), full.len());
        for (a, b) in fast.iter().zip(full.iter()) {
            assert_eq!(a.file_id, b.file_id);
            assert_eq!(a.person_name, b.person_name);
        }
        assert_eq!(fast[0].person_name, None);
        assert_eq!(fast[1].person_name.as_deref(), Some("Ada"));
        assert_eq!(fast[2].person_name, None);
        assert_eq!(fast[3].person_name, None);
    }
}
