# Mini LSM-Tree 设计与学习路线

> 版本：v2（MVP）  
> 日期：2026-10-05  
> 目标：使用已经掌握的 Rust 基础语法，实现一个单线程、可落盘、可重启读取的最小 LSM-tree。

## 1. 项目目标

实现一个最小键值存储引擎：

- `put(key, value)`：写入或覆盖数据。
- `get(key)`：读取最新值。
- `delete(key)`：写入墓碑，遮蔽旧值。
- `flush()`：把 MemTable 按 key 顺序写入 SSTable。
- `open()`：扫描已有 SSTable，恢复文件列表和序列号。

成功标准：

1. Put/Get/Delete 的单元测试通过。
2. MemTable 超过条目阈值后可以刷盘。
3. 正常关闭前调用 `flush()`，重新打开数据库后可以读回数据和删除状态。
4. 所有错误通过 `Result` 返回，不使用 `unsafe`。

本版不提供 WAL。因此进程崩溃时，尚未刷盘的 MemTable 允许丢失；这是 v2 的学习内容。

## 2. MVP 边界

本版实现：

- 单线程读写。
- 使用第三方跳表作为 MemTable。
- 每个 key 在 MemTable 中只保留最新版本。
- 同步 flush，不引入后台线程和 immutable MemTable。
- 多个 SSTable，读取时从新到旧查找。
- 线性扫描 SSTable，不做块索引。
- 墓碑和单调递增的 sequence number。

本版不实现：

- WAL 和崩溃恢复。
- Compaction。
- L0/L1/L2 分层。
- 快照读取和 MVCC。
- 并发读写。
- Bloom Filter、缓存、压缩和范围扫描。
- 校验和与损坏文件修复。

## 3. 技术选型

```toml
[package]
name = "mini-lsm"
version = "0.1.0"
edition = "2024"

[dependencies]
skiplist = "1.2"
```

MemTable 使用 `skiplist::SkipMap`：

```rust
use skiplist::SkipMap;

type MemTable = SkipMap<Vec<u8>, Entry>;
```

选择 `SkipMap` 的原因：

- key 唯一并自动有序。
- 相同 key 再次插入会替换旧值。
- 支持 `insert`、`get`、`iter`、`len` 和 `clear`。
- 有序迭代结果可以直接编码成 SSTable。
- API 接近 `BTreeMap`，不引入并发跳表的 Entry 生命周期和 epoch 回收概念。

## 4. 核心数据结构

### 4.1 版本和值类型

`seq` 表示写入顺序，不能单独表示删除。墓碑使用明确的枚举变体：

```rust
type Seq = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValueKind {
    Put(Vec<u8>),
    Tombstone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    seq: Seq,
    value: ValueKind,
}
```

每次 Put 或 Delete 都先获取新的 `seq`。同一个 key 在 MemTable 中再次写入时，新的 `Entry` 覆盖旧 `Entry`。

### 4.2 引擎

```rust
struct LsmTree {
    memtable: MemTable,
    sstables: Vec<SsTableMeta>,
    next_seq: Seq,
    next_file_id: u64,
    flush_threshold: usize,
    data_dir: PathBuf,
}

struct SsTableMeta {
    id: u64,
    path: PathBuf,
}
```

约定：

- `sstables` 按文件编号从旧到新保存。
- `next_seq` 是下一次写操作使用的序列号。
- `next_file_id` 是下一次 flush 使用的文件编号。
- MVP 使用条目数作为 flush 阈值，例如 1000 条。

## 5. 数据流

### 5.1 Put

1. 分配 `seq = next_seq`，随后递增 `next_seq`。
2. 构造 `Entry { seq, value: ValueKind::Put(value) }`。
3. 插入 MemTable，相同 key 会覆盖旧 Entry。
4. 当 `memtable.len() >= flush_threshold` 时同步调用 `flush()`。

### 5.2 Delete

1. 分配新的 `seq`。
2. 构造 `Entry { seq, value: ValueKind::Tombstone }`。
3. 写入 MemTable，不物理删除旧 SSTable 中的数据。
4. 墓碑和普通值一样参与 flush。

### 5.3 Get

1. 先查 MemTable。
2. 命中 `Put(value)` 时返回值。
3. 命中 `Tombstone` 时返回不存在。
4. MemTable 未命中时，按 SSTable 从新到旧查找。
5. 第一次命中 Put 或 Tombstone 后立即停止。
6. 全部未命中时返回不存在。

推荐签名：

```rust
fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, LsmError>;
```

外层 `Result` 表示 I/O 或格式错误，内层 `Option` 表示 key 是否存在。

### 5.4 Flush

1. 如果 MemTable 为空，直接返回。
2. 创建 `sst_000001.sst.tmp` 临时文件。
3. 按 key 顺序迭代 MemTable，并顺序编码每条记录。
4. 调用 `flush()` 完成用户态缓冲写入。
5. 把临时文件重命名为 `sst_000001.sst`。
6. 将新文件加入 `sstables`。
7. 清空 MemTable，并递增 `next_file_id`。

只有文件写入和重命名成功后才能清空 MemTable。MVP 不要求 `fsync` 级别的掉电保证。

### 5.5 Open

1. 创建或打开数据目录。
2. 找出名称符合 `sst_<id>.sst` 的文件。
3. 按 id 从小到大排序并建立 `sstables`。
4. 扫描文件记录，找出最大的 `seq`。
5. 设置 `next_file_id = max_file_id + 1`。
6. 设置 `next_seq = max_seq + 1`。

目录中遗留的 `.tmp` 文件不加入读取视图。

## 6. SSTable 文件格式

文件由多条记录连续组成，整数统一使用 little-endian：

```text
[key_len:   u32]
[key:       key_len bytes]
[seq:       u64]
[kind:      u8]       0 = Put, 1 = Tombstone
[value_len: u32]
[value:     value_len bytes]
```

Put 示例：

```text
key = "name", seq = 7, kind = 0, value = "Alice"
```

Delete 示例：

```text
key = "name", seq = 8, kind = 1, value_len = 0
```

解码规则：

- `kind == 0` 时读取 `value_len` 个字节。
- `kind == 1` 时要求 `value_len == 0`。
- 其他 kind 返回格式错误。
- 长度字段超过剩余文件长度时返回格式错误。

## 7. 模块结构

```text
mini-lsm/
├── Cargo.toml
├── src/
│   ├── lib.rs
│   ├── error.rs
│   ├── entry.rs
│   ├── memtable.rs
│   ├── sstable.rs
│   └── engine.rs
└── tests/
    └── reopen.rs
```

职责：

- `entry.rs`：`Seq`、`Entry`、`ValueKind`。
- `memtable.rs`：包装 `SkipMap`，提供 put/delete/get/iter/clear。
- `sstable.rs`：记录编码、解码、文件写入和单文件查找。
- `engine.rs`：组织 MemTable 与多个 SSTable，负责 open/put/get/delete/flush。
- `error.rs`：统一 I/O 和文件格式错误。

先按模块职责组织代码，不提前定义复杂 Trait。

## 8. 实现顺序

### M0：项目骨架与 Entry

实现：

- 创建 crate 和上述模块文件。
- 定义 `Seq`、`ValueKind`、`Entry`。
- 定义最小 `LsmError`，先只包装 `std::io::Error`。

验收：

- `cargo check` 通过。
- Entry 的 Put 和 Tombstone 构造测试通过。

### M1：纯内存 MemTable

实现：

- `MemTable::new()`。
- `put(key, entry)`。
- `get(key)`。
- `len()`、`is_empty()`、`clear()`。
- 按 key 有序迭代。

验收：

- Put 后可读。
- 相同 key 覆盖后返回较大 seq 的值。
- Tombstone 可以覆盖 Put。
- 迭代结果按 key 升序。

### M2：记录编解码

实现纯函数，不接触引擎：

```rust
fn write_record<W: Write>(writer: &mut W, key: &[u8], entry: &Entry) -> Result<(), LsmError>;
fn read_record<R: Read>(reader: &mut R) -> Result<Option<(Vec<u8>, Entry)>, LsmError>;
```

验收：Put 和 Tombstone 都能 round trip，截断数据会返回错误。

### M3：单个 SSTable

实现：

- 从 MemTable 写出一个 SSTable。
- 线性扫描单个 SSTable 查找 key。
- 保证写出顺序按 key 递增。

验收：文件关闭后重新打开仍可读取；不存在的 key 返回 `Ok(None)`。

### M4：LsmTree 与多文件读取

实现：

- `LsmTree::open()`。
- `put/get/delete/flush()`。
- 从新到旧搜索 SSTable。
- 恢复 `next_seq` 和 `next_file_id`。

验收：覆盖和删除都能跨多次 flush 生效，重开数据库后结果不变。

### M5：集成测试与整理

必须覆盖：

1. Put/Get。
2. 同 key 覆盖。
3. Delete 遮蔽旧 SSTable 值。
4. Delete 后重新 Put。
5. 多个 SSTable 中选择最新版本。
6. 正常 flush 后重启恢复。
7. 空数据库和不存在的 key。

## 9. 第一段代码

从 `entry.rs` 开始，只写下面这些内容及测试：

```rust
pub type Seq = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueKind {
    Put(Vec<u8>),
    Tombstone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub seq: Seq,
    pub value: ValueKind,
}

impl Entry {
    pub fn put(seq: Seq, value: impl Into<Vec<u8>>) -> Self {
        Self {
            seq,
            value: ValueKind::Put(value.into()),
        }
    }

    pub fn tombstone(seq: Seq) -> Self {
        Self {
            seq,
            value: ValueKind::Tombstone,
        }
    }
}
```

第一轮只完成 Entry，不写 SkipMap、不写文件。确认 enum、所有权和测试都理解后，再进入 M1。

## 10. 后续版本

MVP 完成后按以下顺序演进：

1. WAL：保证 MemTable 尚未 flush 时也能崩溃恢复。
2. 稀疏索引：减少 SSTable 线性扫描。
3. Compaction：合并 SSTable，按最大 seq 保留最新版本并清理安全墓碑。
4. Bloom Filter：减少不存在 key 的文件读取。
5. immutable MemTable 和后台 flush。
6. 快照读取、MVCC 和并发控制。

只有进入 Compaction 后，`seq` 才真正参与跨文件版本选择；在 MVP 中保留它，是为了让文件格式和数据模型可以自然演进。
