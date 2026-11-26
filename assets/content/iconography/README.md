# iconography（图标/符号数据）

本目录是**纯数据**：`map.json` 把符号名映射到用途与渲染图层。v1 不提供图像资源，`asset_path` 全部为 `null`，UI 需要按 `category`/`layer` 自行兜底（文字标签或内置默认图形）。

## map.json 结构

| 字段 | 含义 |
| --- | --- |
| `dataset_version` | 数据包整数版本；改本文件必须 +1（与 `assets/content/manifest.json` 同步） |
| `asset_root` | 未来图像资源的根目录，固定 `assets/content/iconography` |
| `render` | 渲染能力声明；v1 为 `{"format":"none"}`，表示尚未绑定位图/矢量 |
| `symbol_count` | `symbols` 的长度，必须相等（校验脚本强制） |
| `symbols[]` | 符号数组，按 `id` 字典序 |

每个符号：

| 字段 | 取值 | 说明 |
| --- | --- | --- |
| `id` | ASCII snake_case | 稳定标识，代码按它查表，**不按文件名** |
| `symbol` | ASCII snake_case | 符号名（v1 与 `id` 相同，保留二者以便未来别名） |
| `category` | `terrain`/`climate`/`settlement`/`faction`/`resource`/`creature_habitat`/`hazard`/`cosmic`/`ui` | 语义分类，决定 UI 图例与筛选 |
| `layer` | `base_map`（贴底图）、`overlay`（叠加层）、`ui`（界面标记） | 渲染顺序，由 manifest 决定，不靠目录扫描 |
| `purpose` | 中文短句 | 给人看的用途说明；不是渲染文案，不能当 i18n 字符串直接上屏 |
| `asset_path` | `null` 或相对路径 | `null` = 尚未提供图像；替换图像时填 `"iconography/<id>.svg"` |

## 替换为真实图像资源的步骤

1. 把素材放到 `assets/content/iconography/` 下（建议 SVGs，单色、2 的幂尺寸、无外部引用）；
2. 在 `map.json` 中把对应符号的 `asset_path` 从 `null` 改成相对路径（相对 `assets/content/`，例如 `"iconography/mountain.svg"`）；
3. 若新增符号：在 `symbols` 追加一项，同步 `symbol_count`，`id` 必须唯一；
4. 所有文件与 `manifest.json` 的 `dataset_version` 一起 +1；
5. 重新生成 `assets/content/manifest.json`（`sha256`/`bytes`/`total_bytes`/`content_hash`），不要手改数字；
6. 跑 `python .tmp\validate_content.py` 与 `python .tmp\validate_manifest.py`。

## 约定与禁止

- 本文件不参与 `content_hash`（`hash_scope = json_data_and_schema` 只覆盖 JSON 数据与 schema），所以换图不会改变包哈希——但**改 `map.json` 会**，因为它在哈希范围内。
- 禁止在代码里写死图标文件名或按 PNG 文件名排序加载；加载顺序只由 `manifest.json` 的 `files` 列表决定。
- 禁止在 `map.json` 里写中文键；`purpose` 是唯一允许的中文内容字段。
- `asset_path` 指向的文件如缺失，必须显式报错并回落到文字标签，不得静默使用别的图标。
