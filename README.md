# Mini LSM-tree

这是一个用 Rust 从零练习存储引擎的学习项目。目标是实现最小的单线程 LSM-tree：支持 `put`、`get`、`delete`，把内存中的有序数据写成 SSTable，并在正常关闭、重新打开后读回已刷盘的数据。

项目已完成 M0–M5。`LSMTree` 支持读写、删除和重开后读取已刷盘的数据，并有集成测试覆盖。目前项目以库 crate 的形式使用。

## 学习目标

这条路线从 C++ 中熟悉的“容器、指针、文件”出发，逐步练习 Rust 的所有权与借用、`enum` 与模式匹配、迭代器、`Result` 错误传播、`Read`/`Write` I/O trait，以及模块与集成测试。先让每一层独立通过测试，再把它们组合成引擎。

## 目标中的读写路径

```text
put / delete -> 分配 seq -> MemTable (SkipMap) -> 达到阈值 flush -> SSTable 文件
get          -> MemTable -> 从新到旧查找 SSTable
open         -> 扫描目录 <id>.sst -> 恢复文件列表、next_file_id、next_seq
```

- `Entry` 保存序列号 `seq` 和操作类型：`Put(Vec<u8>)` 或 `Tombstone`。
- 同一个 key 在 MemTable 中只保留最新的 `Entry`。删除会写入墓碑，而不是直接移除 key。
- `get` 先查 MemTable，再从最新的 SSTable 向旧文件查找。遇到 `Put` 或 `Tombstone` 都立即停止；墓碑不能被当成“这个文件没有该 key”。
- MemTable 达到阈值时同步刷盘：先写 `<id>.sst.tmp`，再重命名为 `<id>.sst`。写入或重命名失败时，数据仍留在 MemTable 中。
- `open` 会创建缺失的目录，扫描以数字 ID 命名的 SST 文件并忽略 `.tmp` 文件。下一个文件 ID 和序列号根据已有文件恢复。
- 重开数据库可以读回已刷盘的值和删除状态。目前刷盘由写入达到阈值触发，退出时仍留在 MemTable 中的数据会丢失。

## 开发进度

| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| M0 | 定义 `Entry`、`ValueKind`，实现 Put/墓碑构造函数与测试 | 已完成 |
| M1 | 使用 `skiplist::SkipMap` 实现有序 MemTable | 已完成 |
| M2 | 定义错误类型，编解码单条记录并处理截断数据 | 已完成 |
| M3 | 顺序写入、扫描单个 SSTable 文件 | 已完成 |
| M4 | 组合读写路径、同步 flush 和重新打开后的状态恢复 | 已完成 |
| M5 | 测试跨文件覆盖、墓碑、重启与错误路径 | 已完成 |

MVP 暂不实现 WAL、Compaction、Bloom Filter、后台任务、并发读写、快照或 MVCC。

## 当前代码

- `src/entry.rs`：`Seq`、`Entry`、`ValueKind`，以及 Put/墓碑构造函数。
- `src/memtable.rs`：M1 的 `SkipMap<Vec<u8>, Entry>` 包装，提供写入、查询、有序遍历和清空。
- `src/error.rs`：`LsmError`（`Io` / `Corrupt`）和 `Result<T>` 别名。
- `src/sstable.rs`：记录编解码（`write_record` / `read_record`）、`write_sstable`、`find_in_sstable` 和 `SSTableMeta`。
- `src/db.rs`：`LSMTree`，实现 `open` / `put` / `delete` / `get` 和同步 `flush`。
- `src/lib.rs`：导出公开类型，并以 `pub mod db` 暴露引擎。
- `src/main.rs`：仍是 Hello World。

详细设计见 [DESIGN.md](DESIGN.md)。注意其中“模块结构”里的 `engine.rs` 在当前实现中对应 `db.rs`。

## SSTable 文件格式

文件由多条记录连续组成，记录按 key 升序，整数统一使用 little-endian：

```text
[key_len: u32][key: key_len bytes][seq: u64][kind: u8][value_len: u32][value: value_len bytes]
```

- `kind = 0`：Put，后跟 `value_len` 字节的值。
- `kind = 1`：Tombstone，要求 `value_len == 0`。
- 非法 `kind` 或墓碑携带非空值会返回格式错误。记录截断时读取会返回 I/O 错误。

## 运行测试

在项目根目录执行：

```bash
cargo test
```

也可以单独运行某一阶段的测试：

```bash
cargo test --test entry_func_test
cargo test --test memtable_func_test
cargo test --test sstable_func_test
cargo test --test lsmtree_test
```

当前共 20 个集成测试：

- `entry_func_test`（2）：Put / 墓碑构造与 seq 保留。
- `memtable_func_test`（2）：写入、覆盖、查询和有序迭代。
- `sstable_func_test`（10）：记录 round-trip、截断与非法 kind、单文件读写和扫描。
- `lsmtree_test`（6）：内存覆盖、跨 SSTable 覆盖和墓碑遮蔽、删除后重新写入、重开后恢复已刷盘的数据和墓碑，以及查询不存在的 key。

## 已知限制与下一步

- 下一阶段加入 WAL。先记录 Put 和 Delete，再更新 MemTable。重新打开时回放尚未写入 SSTable 的日志。目前未 flush 的数据会在进程退出时丢失。
- `next_seq` 目前只从最新 SST 文件恢复，依赖“seq 单调递增、flush 按文件 id 递增”的不变量；引入 Compaction 后需要改为扫描全部文件或把最大 seq 写入文件元数据。
- `seq` 尚未参与跨文件版本选择：`get` 只按文件从新到旧查找，真正按 seq 选版本是 Compaction / MVCC 之后的事。
- SSTable 查找仍是线性扫描，后续可加稀疏索引和 Bloom Filter。
- 崩溃遗留的 `.tmp` 文件会被忽略，但暂时不会被清理。
