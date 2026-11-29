use minilsm::LsmError;
use minilsm::db::{self, LSMTree};
use tempfile::TempDir;

type Result<T> = std::result::Result<T, LsmError>;

#[test]
fn two_sst_file_read() {
    let tmpdir = TempDir::new().unwrap();
    let tmpdir_path = tmpdir.path();
    let mut lsm = db::LSMTree::open(tmpdir_path.to_path_buf(), 5).unwrap();

    for i in 0..5 {
        let key = format!("key{}", i).into_bytes();
        let value = format!("value{}", i).into_bytes();

        lsm.put(key, value).unwrap();
    }
    // put 循环之后，memtable 为空，key0 只能从 SSTable 读到
    assert_eq!(lsm.get(b"key0".to_vec()).unwrap(), Some(b"value0".to_vec()));

    let readkey = b"key0".to_vec();
    lsm.delete(readkey.clone()).unwrap();

    for i in 5..9 {
        lsm.put(
            format!("key{i}").into_bytes(),
            format!("value{i}").into_bytes(),
        )
        .unwrap();
    }

    assert!(lsm.get(readkey).unwrap().is_none());
}

#[test]
fn reopen_test() -> Result<()> {
    let tmpdir = TempDir::new()?;
    let db_path = tmpdir.path();
    {
        let mut lsm = LSMTree::open(db_path.to_path_buf(), 10)?;
        for i in 0..20 {
            let key = format!("key{i}").into_bytes();
            let value = format!("value{i}").into_bytes();

            lsm.put(key, value)?;
        }
    }

    {
        let mut lsm = LSMTree::open(db_path.to_path_buf(), 1)?;
        for i in 0..20 {
            let key = format!("key{i}").into_bytes();
            let value = format!("value{i}").into_bytes();

            assert_eq!(lsm.get(key)?, Some(value));
        }

        lsm.put(b"newkey".to_vec(), b"newvalue".to_vec())?;
    }

    {
        let mut lsm = LSMTree::open(db_path.to_path_buf(), 5)?;
        assert_eq!(lsm.get(b"key0".to_vec())?, Some(b"value0".to_vec()));
        assert_eq!(lsm.get(b"newkey".to_vec())?, Some(b"newvalue".to_vec()));
    }

    Ok(())
}
