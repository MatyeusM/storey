use super::*;

#[test]
fn round_trip() {
    let dir = std::env::temp_dir().join(format!("storey-core-idx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut ix = Index::new();
    ix.files.push(Record {
        id: "ab".into(),
        display_name: "a.txt".into(),
        original_rel: "a.txt".into(),
        stored_rel: String::new(),
        size: 1,
        tags: BTreeMap::new(),
        duplicates: vec![],
    });
    ix.save(&dir).unwrap();
    let back = Index::load(&dir).unwrap();
    assert_eq!(back.files.len(), 1);
    assert!(back.files[0].location() == "a.txt");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_foreign_headers() {
    let dir = std::env::temp_dir().join(format!("storey-core-idx2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE_NAME), "{}").unwrap();
    assert!(Index::load(&dir).is_err());
    std::fs::write(
        dir.join(FILE_NAME),
        r#"{"storey":{"schema":9,"algorithm":"sha256"}}"#,
    )
    .unwrap();
    assert!(Index::load(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_rejects_escaping_paths() {
    let dir = std::env::temp_dir().join(format!("storey-core-idx3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
            dir.join(FILE_NAME),
            r#"{"storey":{"schema":1,"algorithm":"sha256"},"files":[{"id":"abc","displayName":"x","originalRel":"../../etc/passwd","size":1,"tags":{}}]}"#,
        )
        .unwrap();
    assert!(Index::load(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prefix_resolution() {
    let mut ix = Index::new();
    for id in ["abc123", "abc456", "def789"] {
        ix.files.push(Record {
            duplicates: vec![],
            id: id.into(),
            display_name: id.into(),
            original_rel: id.into(),
            stored_rel: String::new(),
            size: 1,
            tags: BTreeMap::new(),
        });
    }
    assert_eq!(ix.find("abc123").unwrap().id, "abc123");
    assert_eq!(ix.find_prefix("def").unwrap().unwrap().id, "def789");
    assert!(ix.find_prefix("abc").is_err());
    assert!(ix.find_prefix("zzz").unwrap().is_none());
}
