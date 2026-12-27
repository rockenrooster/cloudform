//! Read queries over the metadata cache (with the state DB attached as `st`).

use anyhow::Result;
use cf_proto::{ItemSummary, MediaKind};
use rusqlite::{Connection, OptionalExtension, Row, params};

/// Columns for [`row_summary`]; `?U` must be bound to the user id (favorites).
pub const COLS: &str = "i.uid, i.library_id, i.path, i.kind, i.taken_at, i.tz, i.width, i.height, i.size, i.duration_ms,
  i.thumbhash, i.thumb_v, i.mime, i.origin_device, (f.uid IS NOT NULL)";

/// `FROM` clause joining favorites for user `?1`.
pub const FROM: &str = "items i LEFT JOIN st.favorites f ON f.uid = i.uid AND f.user_id = ?1";

pub fn row_summary(r: &Row<'_>) -> rusqlite::Result<ItemSummary> {
    Ok(ItemSummary {
        uid: r.get(0)?,
        library_id: r.get(1)?,
        path: r.get(2)?,
        kind: if r.get::<_, i64>(3)? == 2 {
            MediaKind::Video
        } else {
            MediaKind::Image
        },
        taken_at: r.get(4)?,
        tz: r.get(5)?,
        width: r.get::<_, i64>(6)? as u32,
        height: r.get::<_, i64>(7)? as u32,
        size: r.get::<_, i64>(8)? as u64,
        duration_ms: r.get::<_, Option<i64>>(9)?.map(|d| d as u64),
        thumbhash: r.get(10)?,
        thumb_v: r.get::<_, i64>(11)? as u32,
        mime: r.get(12)?,
        origin_device: r.get(13)?,
        favorite: r.get(14)?,
    })
}

/// Extra filters shared by timeline queries.
#[derive(Default, Clone, Debug)]
pub struct Filter {
    pub kind: Option<MediaKind>,
    pub device: Option<i64>,
}

impl Filter {
    pub fn sql(&self) -> String {
        let mut s = String::new();
        match self.kind {
            Some(MediaKind::Image) => s.push_str(" AND i.kind = 1"),
            Some(MediaKind::Video) => s.push_str(" AND i.kind = 2"),
            None => {}
        }
        if let Some(d) = self.device {
            s.push_str(&format!(" AND i.origin_device = {d}"));
        }
        s
    }
}

pub fn item(c: &Connection, user_id: i64, libs: &str, uid: &str) -> Result<Option<ItemSummary>> {
    Ok(c.query_row(
        &format!("SELECT {COLS} FROM {FROM} WHERE i.uid = ?2 AND i.library_id IN ({libs})"),
        params![user_id, uid],
        row_summary,
    )
    .optional()?)
}

pub fn items_by_uids(
    c: &Connection,
    user_id: i64,
    libs: &str,
    uids: &[String],
) -> Result<Vec<ItemSummary>> {
    let mut out = Vec::with_capacity(uids.len());
    let mut st = c.prepare(&format!(
        "SELECT {COLS} FROM {FROM} WHERE i.uid = ?2 AND i.library_id IN ({libs})"
    ))?;
    for u in uids {
        if let Some(it) = st.query_row(params![user_id, u], row_summary).optional()? {
            out.push(it);
        }
    }
    out.sort_by(|a, b| b.taken_at.cmp(&a.taken_at).then_with(|| a.uid.cmp(&b.uid)));
    Ok(out)
}

pub fn query(
    c: &Connection,
    user_id: i64,
    sql_where: &str,
    extra: &[&dyn rusqlite::ToSql],
    order_limit: &str,
) -> Result<Vec<ItemSummary>> {
    let mut p: Vec<&dyn rusqlite::ToSql> = vec![&user_id];
    p.extend_from_slice(extra);
    let mut st = c.prepare(&format!(
        "SELECT {COLS} FROM {FROM} WHERE {sql_where} {order_limit}"
    ))?;
    let rows = st.query_map(p.as_slice(), row_summary)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Internal details for one item (path on disk etc.).
pub struct ItemFile {
    pub uid: String,
    pub library_id: i64,
    pub path: String,
    pub name: String,
    pub kind: MediaKind,
    pub thumb_v: u32,
    pub work: i64,
}

pub fn item_file(c: &Connection, uid: &str) -> Result<Option<ItemFile>> {
    Ok(c.prepare_cached(
        "SELECT uid, library_id, path, name, kind, thumb_v, work FROM items WHERE uid = ?1",
    )?
    .query_row([uid], |r| {
        Ok(ItemFile {
            uid: r.get(0)?,
            library_id: r.get(1)?,
            path: r.get(2)?,
            name: r.get(3)?,
            kind: if r.get::<_, i64>(4)? == 2 {
                MediaKind::Video
            } else {
                MediaKind::Image
            },
            thumb_v: r.get::<_, i64>(5)? as u32,
            work: r.get(6)?,
        })
    })
    .optional()?)
}

/// SQL condition: the path or folder in `col` is the one bound to `at`, or below it. As one range
/// ('0' comes right after '/'), so an index on the column finds them, also in a join: no scan of the
/// whole table. The few names in it that only begin like `at` (`Trip` and `Trip.jpg`) are left out.
pub fn at_or_below(col: &str, at: &str) -> String {
    format!("({col} >= {at} AND {col} < {at} || '0' AND ({col} = {at} OR {col} > {at} || '/'))")
}

/// SQL condition: item lies in `dir` (bound to `param`) or below; every item for `""`.
pub fn under(dir: &str, param: &str) -> String {
    if dir.is_empty() {
        format!("{param} = ''")
    } else {
        at_or_below("i.dir", param)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder and what's below it, whatever they're called, and by the index in a join too. (Asking
    /// who added one file used to read every backup in the library.)
    #[test]
    fn a_folder_is_found_by_its_index() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE sent(library_id INTEGER, path TEXT, phone INTEGER);
             CREATE INDEX sent_path ON sent(library_id, path);
             CREATE TABLE phones(id INTEGER PRIMARY KEY);
             INSERT INTO phones VALUES (1);",
        )
        .unwrap();
        let names = [
            "Trip",
            "Trip/a.jpg",
            "Trip/x/b.jpg",
            "Trip/\u{1F600}",
            "Trip.jpg",
            "Trip 2/a.jpg",
            "Trip-1/a.jpg",
            "Trip0",
            "trip/a.jpg",
            "Tri",
            "%/a.jpg",
            "é/a.jpg",
        ];
        for n in names {
            c.execute("INSERT INTO sent VALUES (1, ?1, 1), (2, ?1, 1)", [n])
                .unwrap();
        }
        let sql = format!(
            "SELECT s.path FROM sent s JOIN phones p ON p.id = s.phone WHERE s.library_id = ?1 AND {}",
            at_or_below("s.path", "?2")
        );
        let strings = |sql: &str, at: &str, column: usize| {
            let mut st = c.prepare(sql).unwrap();
            let rows = st.query_map(params![1, at], |r| r.get(column)).unwrap();
            let mut v: Vec<String> = rows.map(|r| r.unwrap()).collect();
            v.sort();
            v
        };
        for at in ["Trip", "Trip/x", "trip", "Tri", "%", "é", "x", ""] {
            let under = format!("{at}/");
            let mut want = names.to_vec();
            want.retain(|n| *n == at || n.starts_with(&under));
            want.sort();
            assert_eq!(strings(&sql, at, 0), want, "{at}");
        }
        let plan = strings(&format!("EXPLAIN QUERY PLAN {sql}"), "Trip", 3).join("\n");
        assert!(plan.contains("path>? AND path<?"), "{plan}");
    }
}
