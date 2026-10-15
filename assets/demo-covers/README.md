# 演示封面素材（demo-covers）

截图回归夹具（`crates/app/tests/screenshots.rs`）与演示库生成器
（`fixtures/demo/make-demo-library.py`）共用的一组**原创**漫画封面 / 内页素材。

## 来源与许可

- 全部由 `scripts/make-demo-covers.py` **程序化生成**（几何插画 + 丝网点阵 + 排版），
  固定随机种子、可复现。
- **不是任何真实作品的封面**：没有第三方角色、logo、扫描件或其它受版权保护的素材，
  书名与「拾光漫画」出版社均为虚构——用于截图 / 演示没有版权与商标风险。
- 素材本身属于本项目资产，随根目录的 `MIT OR Apache-2.0` 双许可发布。

## 文件约定

| 文件 | 用途 |
|---|---|
| `<slug>-cover.png` | 封面（主标题 + 英文副标 + 出版条），卡片 / 阅读器页面用 |
| `starfall-drift-page-a/-page-b.png` | 《星际漂流》内页（混排双页截图用） |
| `starfall-drift-wide.png` | 横向跨页（横向页截图用） |
| `mountain-tales-cover-b.png` | 《山海拾遗》第二期变体（系列 / 搜索截图里的同系列两卷） |
| `night-flight-cover-b.png` | 《夜航西飞》第二期变体（系列 / 卷二里的同系列两卷） |

**文件名是套用契约**：测试夹具与演示脚本按名引用，换素材（例如以后换成 AI 生图）
请保持文件名不变；若来源变化，同步更新本节说明。

## 重新生成

```bash
python3 scripts/make-demo-covers.py
```

改画风 / 书目后要刷新截图基线：

```bash
UPDATE_SCREENSHOTS=1 ./scripts/run.sh test -p comic-suite-desktop --test screenshots
```

再把挑中的基线拷到 `website/assets/`（映射见 `website/README.md`）。
