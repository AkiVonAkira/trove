use crate::printers::history::Candidates;

#[test]
fn matches_indexed_part_stems() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Studio/Chess Set");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Castle Tower.stl"), [0; 128]).unwrap();
    std::fs::write(folder.join("Readme.txt"), b"instructions").unwrap();
    let mut db = crate::db::open(&dir.path().join("test.db")).unwrap();
    db.execute(
        "INSERT INTO libraries(id,name,type,path) VALUES ('lib','Test','local',?1)",
        [dir.path().to_string_lossy()],
    )
    .unwrap();
    super::persist_scan(&mut db, "lib", dir.path()).unwrap();
    let models = super::build_dataset(&db).unwrap().models;
    assert!(models[0].parts.is_empty());
    let names = Candidates::read(&db).unwrap();
    let id = Some(models[0].id.as_str());
    assert_eq!(names.best("Castle-Tower_plate_2_PLA_0.2_1h2m.gcode"), id);
    assert_eq!(names.best("chess_set.gcode"), id);
    assert_eq!(names.best("Readme.gcode"), None);
}
