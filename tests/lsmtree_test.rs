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

#[test]
fn put_get_and_overwrite_in_memtable() -> Result<()> {
    let tmpdir = TempDir::new()?;
    let dir_path = tmpdir.path();
    let mut lsm = LSMTree::open(dir_path.to_path_buf(), 10)?;

    let keys = [b"0".to_vec(), b"1".to_vec()];
    let values = [b"v0".to_vec(), b"v1".to_vec()];
    for i in 0..keys.len() {
        lsm.put(keys[i].clone(), values[i].clone())?;
    }

    lsm.put(b"key1".to_vec(), b"value1".to_vec())?;

    assert_eq!(lsm.get(b"key1".to_vec())?, Some(b"value1".to_vec()));

    lsm.put(b"key1".to_vec(), b"value2".to_vec())?;

    assert_eq!(lsm.get(b"key1".to_vec())?, Some(b"value2".to_vec()));

    Ok(())
}

#[test]
fn overwrite_across_sstables() -> Result<()> {
    let tmpdir = TempDir::new()?;
    let dir_path = tmpdir.path();
    let mut lsm = LSMTree::open(dir_path.to_path_buf(), 3)?;

    let mut keys: Vec<Vec<u8>> = Vec::new();
    let mut oldvalues: Vec<Vec<u8>> = Vec::new();
    let mut newvalues: Vec<Vec<u8>> = Vec::new();
    let all_elements = 8;
    for i in 0..all_elements {
        keys.push(format!("key{i}").into_bytes());
        oldvalues.push(format!("old-{i}").into_bytes());
        newvalues.push(format!("new-{i}").into_bytes());
    }

    for i in 0..all_elements {
        lsm.put(keys[i].clone(), oldvalues[i].clone())?;
    }

    lsm.put(b"tmpkey".to_vec(), b"tmpvalue".to_vec())?;

    for i in 0..all_elements {
        lsm.put(keys[i].clone(), newvalues[i].clone())?;
    }

    for i in 0..all_elements {
        assert_eq!(lsm.get(keys[i].clone())?, Some(newvalues[i].clone()));
    }

    Ok(())
}

#[test]
fn put_after_delete() -> Result<()> {
    let tmpdir = TempDir::new()?;
    let dir_path = tmpdir.path();
    let mut lsm = LSMTree::open(dir_path.to_path_buf(), 1)?;

    let key = b"key".to_vec();
    lsm.put(key.clone(), b"value".to_vec())?;
    lsm.delete(key.clone())?;
    assert_eq!(lsm.get(key.clone())?, None);

    lsm.put(key.clone(), b"new".to_vec())?;
    assert_eq!(lsm.get(key.clone())?, Some(b"new".to_vec()));

    Ok(())
}

#[test]
fn reopen_keeps_delete_state() -> Result<()> {
    let tmpdir = TempDir::new()?;
    let dir_path = tmpdir.path();

    {
        let mut lsm = LSMTree::open(dir_path.to_path_buf(), 1)?;
        lsm.put(b"key".to_vec(), b"value".to_vec())?;
        lsm.delete(b"key".to_vec())?;
    }

    {
        let mut lsm = LSMTree::open(dir_path.to_path_buf(), 1)?;

        assert!(lsm.get(b"key".to_vec())?.is_none());
        assert!(lsm.get(b"nerver".to_vec())?.is_none());
    }
    Ok(())
}
