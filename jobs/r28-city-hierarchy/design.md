# R28 城市/地区层级 设计

## 1. 问题

R27 的地理层只有 `Region` 与 `Location` 两级：地点直接挂在区域上，没有「城市」这个可被命名、计数、继承的实体。`docs/15` 的 S6-E1/S7-E1 仍是 D1，`docs/09` OPEN-46 明确缺口是“没有 City/真实行政区/经纬度”。本批要把层级补成三级，但不伪造真实行政区。

## 2. 取舍

### 城市是什么

`City` 是**区域内的地点集合**，不是行政区：

- 有稳定 `id`（复用 `EntityKind::Settlement`，`counter = region_counter`）。
- 有 `region` 唯一上级；城市不跨区域。
- 有 `locations: BTreeSet<EntityId>`，一个地点只能属于一个城市。
- 有 `founded_tick`、`name`（`"{region_name}城"`）。
- 有可选 `reference: Option<CityReference>`，只是气候带类比标签。
- **没有**边界、政府、议会、独立财政、城市人口普查、城市间距离。

地点仍只挂 `region`，`city` 是从 `Physical.cities.locations` 反查的投影字段，不是第二上级。这样不会出现“地点有两个父亲”的歧义。

### 现实参照

`crates/world-sim/src/geo.rs` 给 15 个气候码各配一座现实参照城市：

| 气候码 | 参照 | 国家/地区 | 纬度 | 经度 |
|---|---|---|---|---|
| 0 | 马瑙斯 | BR | -3.10 | -60.02 |
| 1 | 孟买 | IN | 19.08 | 72.88 |
| 2 | 达累斯萨拉姆 | TZ | -6.79 | 39.28 |
| 3 | 利雅得 | SA | 24.71 | 46.68 |
| 4 | 乌鲁木齐 | CN | 43.83 | 87.62 |
| 5 | 乌兰巴托 | MN | 47.89 | 106.91 |
| 6 | 巴塞罗那 | ES | 41.39 | 2.17 |
| 7 | 宿州 | CN | 33.63 | 116.98 |
| 8 | 伦敦 | GB | 51.51 | -0.13 |
| 9 | 芝加哥 | US | 41.88 | -87.63 |
| 10 | 丹佛 | US | 39.74 | -104.99 |
| 11 | 雅库茨克 | RU | 62.03 | 129.68 |
| 12 | 诺里尔斯克 | RU | 69.35 | 88.20 |
| 13 | 伊卢利萨特 | GL | 69.22 | -51.10 |
| 14 | 拉萨 | CN | 29.65 | 91.14 |

坐标存整数微度（百万分之一度），域层不引入浮点。`CITY_REFERENCE_NOTE` 写明“作者选取的 15 个气候代表城市，坐标为公开城市中心近似值（±0.01°），不是世界坐标”。未知气候码返回 `None`，不猜。

### schema 与存储

`Physical` 末尾追加：

```rust
pub cities: BTreeMap<EntityId, City>,
```

`SchemaVersion` 29→30，`world-store` 支持集只留 30；29 及更旧按既有政策拒绝，无迁移器。选末尾追加是因为快照字段顺序稳定、旧字段不动，便于逐字节对照。

### 物化

`materialise` 在每个 region 的循环里：

1. 建 region 的 2 个 location（原有逻辑）。
2. `city_locations` 收集这 2 个 location id。
3. `city_id = entity(EntityKind::Settlement, region_counter, correlation_id)`。
4. 插入 `City { id, region, name: format!("{region_name}城"), founded_tick: state.meta.tick, locations: city_locations, reference: reference_city_for_climate(climate_code) }`。

城市只建一次，运行期没有建城/拆城系统，因此 RNG、tick 顺序、系统注册表都不变。

### 投影

`GeographyView` 追加 `cities: Vec<CityRow>`；`LocationRow` 追加 `city: Option<String>` 与 `city_name: Option<String>`。

`CityRow` 字段：

`id / region / region_name / name / founded_tick / location_count / alive_beings / reference_name / reference_country_code / reference_latitude_micro_deg / reference_longitude_micro_deg`

`city_by_location` 从 `Physical.cities.locations` 建 `location -> city` 映射，按 city id 升序输出城市行；城市活人按覆盖地点求和，死者不计。没有城市的旧状态地点输出 `null`，UI 显示“未归属城市”。

### Studio

`GeographyPanel`：

- 指标卡加“城市数”。
- 新增城市表：城市 id、名称、所属区域、地点数、活人、现实参照（国家 + 两位小数经纬度）；没有参照显示“无现实参照”。
- 地点表加“所属城市”列；没有城市显示“未归属城市”。
- 面板说明明确“现实参照只是气候带类比，不是世界坐标”。

`client.ts` 的 `REQUIRED_BODY_FIELDS.geography` 加 `cities`，空视图加 `cities: []`；所有地理/地图夹具补 `cities`/`city`/`city_name`。

### worldctl

`info` 追加只读 `city_count`，便于真实世界证据直接读数；不新增视图。

## 3. 失败与降级

| 场景 | 行为 |
|---|---|
| 未知气候码 | `reference_city_for_climate` 返回 `None`，城市照建，UI 显示“无现实参照” |
| 城市指向不存在的 region | 投影 `region_name` 空串，不编造 |
| 地点没有城市 | `city=null` / `city_name=null`，UI 显示“未归属城市” |
| schema 29 旧快照 | 公开读取器拒绝，测试 `a_written_schema_29_file_is_refused_by_the_public_reader` |
| 城市覆盖跨区地点 | 物化测试断言每城地点都属于同区；运行期无写者，不存在增量越界 |

## 4. 确定性

- 城市 id 只由 `region_counter` 决定，`BTreeMap`/`BTreeSet` 稳定排序。
- 参照表是常量；经纬度是整数微度，不做浮点运算。
- `materialise` 建城不调用 RNG；两档真实世界事件/变更计数与 R27 逐位相同（28 人 54,845 / 1,856,570；1000 人 7,829 / 4,403,465），只有 `state_hash` 因 schema+新字段改变。
- `kernel-vectors` 的 `domain.envelope.command` 只因 `schema_version` 29→30 变化，50 向量总数与 4,086 字节不变。

## 5. 已知缺口

- 城市没有边界、政府、财政、人口普查、城市间距离/路网。
- 现实参照是作者选取的 15 个气候代表，不是全球城市抽样，也不是世界坐标。
- 没有建城/拆城/迁城命令；城市数在开局固定等于 region 数。
- `EntityKind::Settlement` 复用为城市 id，没有新增 `EntityKind::City` 编码；若未来需要区分“城市/殖民地/要塞”，再评估新种类。
- 城市名 `"{region_name}城"` 是机械派生，没有命名表/文化命名规则。
