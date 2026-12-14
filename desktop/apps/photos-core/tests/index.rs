mod common;
use pikko_photos_core::{Index, NewPhoto, Order};

fn np(rel: &str, taken: Option<i64>, mtime: i64) -> NewPhoto {
    NewPhoto {
        rel_path: rel.into(),
        mtime,
        size: 10,
        taken_unix: taken,
        lat_lon: None,
        width: 4,
        height: 3,
        orientation: 1,
    }
}

#[test]
fn upsert_orders_and_pages() {
    let d = tempfile::tempdir().unwrap();
    let ix = Index::open(&d.path().join("sub/dir/index.db")).unwrap();
    ix.upsert(&np("a.jpg", Some(100), 1));
    ix.upsert(&np("b.jpg", Some(300), 1));
    ix.upsert(&np("c.jpg", Some(200), 1));
    assert_eq!(ix.count(), 3);
    let newest: Vec<_> = ix
        .photos(Order::NewestFirst, 0, 10)
        .into_iter()
        .map(|p| p.rel_path)
        .collect();
    assert_eq!(newest, ["b.jpg", "c.jpg", "a.jpg"]);
    let oldest: Vec<_> = ix
        .photos(Order::OldestFirst, 1, 1)
        .into_iter()
        .map(|p| p.rel_path)
        .collect();
    assert_eq!(oldest, ["c.jpg"]);
    // upsert replaces by path
    ix.upsert(&np("a.jpg", Some(900), 2));
    assert_eq!(ix.count(), 3);
    assert_eq!(ix.photos(Order::NewestFirst, 0, 1)[0].rel_path, "a.jpg");
}

#[test]
fn reopen_keeps_data_and_corrupt_db_is_rebuilt() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("index.db");
    {
        let ix = Index::open(&p).unwrap();
        ix.upsert(&np("a.jpg", Some(1), 1));
    }
    assert_eq!(Index::open(&p).unwrap().count(), 1);
    std::fs::write(
        &p,
        b"this is not a database, just junk bytes that sqlite will refuse",
    )
    .unwrap();
    let ix = Index::open(&p).unwrap(); // deleting it only costs a rescan
    assert_eq!(ix.count(), 0);
}
