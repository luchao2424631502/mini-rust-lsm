use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use crate::entry::Entry;
use crate::error::Result;
use crate::sstable::{SSTableMeta, write_sstable};
use crate::{MemTable, Seq, ValueKind, find_in_sstable, read_record};

pub struct LSMTree {
    memtable: MemTable,
    sstables: Vec<SSTableMeta>, //
    next_seq: u64,              // 最新seq号
    next_file_id: u64,          // 最新sst文件id
    flush_threshold: usize,
    data_dir: PathBuf, // db工作目录
}

// TODO: path是空文件下 max_seq = 0的语义不正确
fn max_seq_in_sstable(path: PathBuf) -> Result<Seq> {
    let file = File::open(path)?;
    let mut input = BufReader::new(file);
    let mut max_seq: Seq = 0u64;
    while let Some((_, value)) = read_record(&mut input)? {
        max_seq = max_seq.max(value.seq);
    }
    Ok(max_seq)
}

impl LSMTree {
    /*
    path: 目录路径, 不假设目录是否存在

    暂时没有WAL, 那么memtable中的数据会丢失
    1. 恢复所有sstable信息 -> lsmtree中
    2. 恢复最大sst id
    3. 恢复最大seq (从最新sst文件中)
     */
    pub fn open(path: PathBuf, flush_threshod: usize) -> Result<Self> {
        // 幂等创建,已存在目录路径无影响
        std::fs::create_dir_all(&path)?;

        // reopen -> recovery: 检测文件 .tmp不管 但是xxx.sst全部需要检测出
        let mut tables: Vec<SSTableMeta> = Vec::new();
        for item in std::fs::read_dir(&path)? {
            let entry = item?;
            let filename = entry.file_name();
            let Some(name) = filename.to_str() else {
                continue;
            };

            // sst文件
            let Some(id_str) = name.strip_suffix(".sst") else {
                continue;
            };
            let Ok(id) = id_str.parse::<u64>() else {
                continue;
            };

            tables.push(SSTableMeta {
                id: id,
                path: path.join(filename),
            });
        }

        let next_file_id = tables.iter().map(|t| t.id).max().map_or(0, |id| id + 1);
        tables.sort_by(|a, b| a.id.cmp(&b.id));

        // [todo]: 引入compaction后 max_seq不一定在最后一个文件中
        let next_seq: Seq = match tables.last() {
            Some(last_file) => max_seq_in_sstable(last_file.path.clone())? + 1,
            None => 0,
        };

        Ok(Self {
            memtable: MemTable::new(),
            sstables: tables,
            //
            next_seq: next_seq,
            next_file_id: next_file_id,
            flush_threshold: flush_threshod,
            data_dir: path,
        })
    }

    pub fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<()> {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.memtable.put(key, Entry::put(seq, value));
        if self.memtable.len() >= self.flush_threshold {
            self.flush()?;
        }

        Ok(())
    }

    pub fn delete(&mut self, key: Vec<u8>) -> Result<()> {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.memtable.put(key, Entry::tombstone(seq));
        if self.memtable.len() >= self.flush_threshold {
            self.flush()?;
        }

        Ok(())
    }

    /*
       1. memtable -> 命中
       2. sstable -> 从最新到最旧
    */
    pub fn get(&mut self, key: Vec<u8>) -> Result<Option<Vec<u8>>> {
        // 1.
        if let Some(found) = self.memtable.get(&key) {
            match &found.value {
                ValueKind::Put(val) => return Ok(Some(val.clone())),
                ValueKind::Tombstone => return Ok(None),
            }
        }

        // 2.
        for sst in self.sstables.iter().rev() {
            if let Some(entry) = find_in_sstable(&sst.path, &key)? {
                match entry.value {
                    ValueKind::Put(val) => return Ok(Some(val)),
                    ValueKind::Tombstone => return Ok(None),
                }
            }
        }

        Ok(None) // 没有读取到就是, 默认就是 Not found
    }

    /* forward-ground flush */
    fn flush(&mut self) -> Result<()> {
        if self.memtable.is_empty() {
            return Ok(());
        }

        let flush_file_id = self.next_file_id;

        // 1. 写临时文件
        let tmp_file = self.data_dir.join(format!("{flush_file_id:06}.sst.tmp"));
        write_sstable(&tmp_file, &self.memtable)?;

        // 2. rename原子发布
        let dst_file = self.data_dir.join(format!("{flush_file_id:06}.sst"));
        std::fs::rename(&tmp_file, &dst_file)?;
        // 2.1 内存中发布信息
        self.sstables.push(SSTableMeta {
            id: flush_file_id,
            path: dst_file,
        });

        self.next_file_id += 1;

        // 3. 清空memtable
        self.memtable.clear();

        Ok(())
    }
}
