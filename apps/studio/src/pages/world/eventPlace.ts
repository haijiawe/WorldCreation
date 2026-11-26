/**
 * 按地点筛事件：从地图挑一个区域或地点，把筛选带到事件分区。
 *
 * ## 为什么筛选要按「一组 place_id」而不是一个 id
 *
 * 事件的 `place_id` 只可能是两种粒度：一个 location，或者一个 region（JOB-0087 的
 * 三条规则）。所以「看这一区的事」必须同时包含该区自己**和区内每个地点**——否则
 * 读者点了区名，看到的事件却漏掉区里所有城里的交易，会以为是地图漏了。
 *
 * ## 为什么不是查询参数
 *
 * `event_feed` 不支持地点过滤（契约只有游标与条数），所以这里是**纯前端**筛选，
 * 作用范围只是容器已加载的那几页。界面必须同时写「命中 X / 已加载 Y」，否则读者会
 * 把这当成全量。
 */
import type { EventRow, LocationRow, RegionRow } from '@worldcreation/contracts';

/** 一次地点筛选：一组允许的 `place_id` 与一句给人看的名字。 */
export interface EventPlaceFilter {
  readonly ids: readonly string[];
  readonly label: string;
}

/** 「这一区的事」＝区域自己 + 区内所有地点。 */
export function placeFilterForRegion(
  region: RegionRow,
  locations: readonly LocationRow[],
  regionName: string,
): EventPlaceFilter {
  const ids = [region.id];
  for (const location of locations) {
    if (location.region === region.id) {
      ids.push(location.id);
    }
  }
  return { ids, label: regionName };
}

/** 「这个地点的事」＝只有它自己。 */
export function placeFilterForLocation(location: LocationRow, locationName: string): EventPlaceFilter {
  return { ids: [location.id], label: locationName };
}

/**
 * 筛事件。
 *
 * `filter === null` 表示不筛，此时**原样返回同一个引用**（几处 `useMemo` 拿它当依赖）。
 * `place_id` 为 null 的事件（与地点无关）在有任何筛选时都不出现：它不属于任何地点，
 * 硬塞进「这一区的事」就是编造归属。
 */
export function filterEventsByPlace(
  events: readonly EventRow[],
  filter: EventPlaceFilter | null,
): readonly EventRow[] {
  if (filter === null) {
    return events;
  }
  const allowed = new Set(filter.ids);
  return events.filter((event) => {
    const place = (event.place_id ?? '').trim();
    return place !== '' && allowed.has(place);
  });
}
