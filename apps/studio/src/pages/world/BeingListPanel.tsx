/**
 * 生灵列表：表格化的只读投影 + 纯前端筛选。
 *
 * 为什么不在这里发请求：`useProjectionPanel` 的游标分页由调用方（`WorldPage`）持有，
 * 这个世界一条查询对应一个面板。表格只负责把已加载的行画出来，所以筛选天然是
 * 「只过滤当前页」——这一点必须在界面上说清楚，而不是让用户以为筛掉了整个世界。
 *
 * 每个数值配两条信息：细条宽度（`basisPointsWidth`）与数字（`formatBasisPoints`），
 * 两者同源，测试会核对「条宽 = 数值 × 1%」，避免条和数字各说一套。
 */
import type { BeingRow, BirthRow, WorldOverviewRow } from '@worldcreation/contracts';

import { PanelStatus } from '../panelStates';
import { panelRows, type PanelState } from '../useProjectionPanel';
import { basisPointsWidth, clampBasisPoints, formatBasisPoints } from './format';
import { PanelPager } from './PanelPager';
import { beingEmptyCopy } from './states';

/** 筛选维度：只区分「全部」与「存活」，不做姓名/位置搜索（不引入输入法状态的复杂度）。 */
export type BeingFilter = 'all' | 'alive';

export interface BeingListPanelProps {
  readonly state: PanelState<BeingRow>;
  readonly filter: BeingFilter;
  readonly onFilterChange: (next: BeingFilter) => void;
  readonly reload: () => void;
  readonly loadMore: () => void;
  /** 概览行只用于解释「为什么空」，不参与筛选；未就绪时为 null。 */
  readonly overview: WorldOverviewRow | null;
}

export function BeingListPanel({
  state,
  filter,
  onFilterChange,
  reload,
  loadMore,
  overview,
}: BeingListPanelProps) {
  const rows = panelRows(state);
  const aliveInPage = rows.filter((being) => being.alive).length;
  const visible = filter === 'alive' ? rows.filter((being) => being.alive) : rows;
  const emptiness = beingEmptyCopy(overview);

  return (
    <section className="panel world-panel" data-testid="panel-being-list">
      <h2>生灵列表</h2>
      <p className="panel__note">
        view <code>being_list</code> · 游标分页，每次只取一页；表格里的筛选只作用于已加载的行。
      </p>

      <PanelStatus
        panel="being-list"
        state={state}
        loadingText="正在加载生灵列表…"
        emptyText={emptiness.text}
        onReload={reload}
      />
      {state.status === 'empty' ? (
        <p
          className="world-notice world-notice--info"
          data-testid="being-list-empty-reason"
          data-reason={emptiness.kind}
        >
          {emptiness.detail}
        </p>
      ) : null}

      {rows.length > 0 ? (
        <>
          <div className="world-filter" role="group" aria-label="生灵筛选">
            <button
              type="button"
              className={filter === 'all' ? 'world-filter__button world-filter__button--on' : 'world-filter__button'}
              aria-pressed={filter === 'all'}
              data-testid="being-filter-all"
              onClick={() => {
                onFilterChange('all');
              }}
            >
              全部
            </button>
            <button
              type="button"
              className={
                filter === 'alive' ? 'world-filter__button world-filter__button--on' : 'world-filter__button'
              }
              aria-pressed={filter === 'alive'}
              data-testid="being-filter-alive"
              onClick={() => {
                onFilterChange('alive');
              }}
            >
              仅存活
            </button>
            <span className="world-filter__count" data-testid="being-filter-count">
              当前页 {rows.length} 条 · 存活 {aliveInPage} 条
            </span>
          </div>
          {/*
           * 这句话是筛选语义的一部分，不是装饰：分页后端只返回一页，
           * 「仅存活」永远只在本页生效，未加载的页不参与筛选。
           */}
          <p className="world-filter__scope" data-testid="being-filter-scope" data-filter={filter}>
            {filter === 'alive'
              ? `仅过滤当前页：本次只在这 ${rows.length} 条已加载的生灵里筛选，未加载的页不参与；翻页后按同一筛选显示。`
              : '筛选范围说明：任何筛选都只作用于当前已加载的页，未加载的页不参与。'}
          </p>

          <table className="world-table" data-testid="being-table">
            <caption className="world-table__caption">
              生灵 {visible.length} / {rows.length} 行（当前页）
            </caption>
            <thead>
              <tr>
                <th scope="col">姓名</th>
                <th scope="col">位置</th>
                <th scope="col">出生</th>
                <th scope="col">饥饿</th>
                <th scope="col">能量</th>
                <th scope="col">状态</th>
              </tr>
            </thead>
            {/*
             * tbody 保留 `being-list-rows` 这个 testid：表格化之前它是行容器的名字，
             * 现有测试按行数断言它，语义没变就不改名。
             */}
            <tbody data-testid="being-list-rows">
              {visible.map((being) => (
                <tr
                  key={being.being_id}
                  data-testid={`being-row-${being.being_id}`}
                  data-alive={being.alive}
                >
                  <th scope="row" className="world-table__name" data-testid={`being-name-${being.being_id}`}>
                    {being.name}
                  </th>
                  <td>
                    <span data-testid={`being-location-${being.being_id}`}>{being.location_name}</span>{' '}
                    <code className="facts__path" data-testid={`being-location-id-${being.being_id}`}>
                      {being.location_id}
                    </code>
                  </td>
                  <td>
                    <BirthCell being={being} birth={being.birth} />
                  </td>
                  <td>
                    <BasisPointsMeter
                      label={`${being.name} 的饥饿`}
                      kind="hunger"
                      valueBp={being.hunger_bp}
                      testId={`being-hunger-${being.being_id}`}
                    />
                  </td>
                  <td>
                    <BasisPointsMeter
                      label={`${being.name} 的能量`}
                      kind="energy"
                      valueBp={being.energy_bp}
                      testId={`being-energy-${being.being_id}`}
                    />
                  </td>
                  <td>
                    <span
                      className={being.alive ? 'badge badge--alive' : 'badge badge--dead'}
                      data-testid={`being-alive-${being.being_id}`}
                    >
                      {being.alive ? '存活' : '已死亡'}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>

          {visible.length === 0 ? (
            <p className="world-notice world-notice--warn" data-testid="being-filter-empty">
              当前页没有匹配的行：本页 {rows.length} 条生灵中没有存活的。切到「全部」可以看到它们（含已死亡），
              或加载更多页后再筛。
            </p>
          ) : null}
        </>
      ) : null}

      <PanelPager panel="being-list" state={state} onLoadMore={loadMore} />
    </section>
  );
}

/**
 * 出生列：第一行性别、整岁与出生户，第二行四柱；没有台账时只显示“未登记”。
 *
 * `null` 与“没有出生记录”不是一回事：这里的 null 来自投影端，
 * 表示该状态没有出生台账（例如 `census` 诊断路径），不是引擎编造了一个
 * 无性别、无八字的人。户号 0 表示出生时没有立户，同样不伪造人数。
 */
function BirthCell({ being, birth }: { readonly being: BeingRow; readonly birth: BirthRow | null }) {
  if (birth === null) {
    return (
      <span
        className="world-table__birth"
        data-testid={`being-birth-${being.being_id}`}
        title="该投影没有出生台账（诊断状态或旧世界）"
      >
        未登记
      </span>
    );
  }
  const sex = birth.sex === 'male' ? '男' : '女';
  const hour = String(birth.birth_hour).padStart(2, '0');
  const minute = String(birth.birth_minute).padStart(2, '0');
  const summary = birth.household;
  const household =
    birth.household_id === 0
      ? '未立户'
      : summary === null
        ? `户 ${birth.household_id}（${birth.household_size} 人）`
        : `户 ${birth.household_id}（${summary.alive_count} 存活 / ${summary.member_count} 出生）`;
  const householdTitle =
    birth.household_id === 0
      ? '未立户'
      : summary === null
        ? `出生户 ${birth.household_id}，同户存活 ${birth.household_size} 人`
        : summary.alive_count === 0
          ? `出生户 ${birth.household_id}，共 ${summary.member_count} 人，当前无存活成员`
          : `出生户 ${birth.household_id}，共 ${summary.member_count} 人；推定户主 ${summary.head_name ?? '未知'}；当前多住 ${summary.current_location_name ?? '未知'}`;
  const householdNote =
    summary === null || birth.household_id === 0
      ? null
      : summary.alive_count === 0
        ? `无存活成员（共 ${summary.member_count} 人）`
        : `推定户主 ${summary.head_name ?? '未知'} · 当前多住 ${summary.current_location_name ?? '未知'}`;
  return (
    <>
      <span
        data-testid={`being-birth-${being.being_id}`}
        title={`出生：世界日 ${birth.birth_day} ${hour}:${minute} · 祖德 ${birth.ancestral_virtue} · ${householdTitle}（不是当前住址）`}
      >
        {sex} · {birth.age_years} 岁 · {household}
      </span>
      <span className="world-table__birth" data-testid={`being-pillars-${being.being_id}`}>
        {birth.pillars.join(' ')}
      </span>
      {householdNote === null ? null : (
        <span className="world-table__birth" data-testid={`being-household-${being.being_id}`}>
          {householdNote}
        </span>
      )}
    </>
  );
}

/**
 * 一条基点细条：`role="meter"` 让读屏软件读到数值，宽度与数字由同一组函数算出。
 *
 * `data-value-bp` 暴露原始基点数（测试与排查用），`aria-valuenow` 用 0..100 的百分比，
 * 两者都由钳制后的值算出，不会互相矛盾。
 */
export function BasisPointsMeter({
  label,
  kind,
  valueBp,
  testId,
}: {
  readonly label: string;
  readonly kind: 'hunger' | 'energy';
  readonly valueBp: number;
  readonly testId: string;
}) {
  const clamped = clampBasisPoints(valueBp);
  const percent = clamped / 100;
  return (
    <span
      className="world-meter"
      data-testid={testId}
      data-kind={kind}
      data-value-bp={clamped}
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      aria-valuetext={formatBasisPoints(clamped)}
    >
      <span className="world-meter__track" aria-hidden="true">
        <span
          className="world-meter__fill"
          data-testid={`${testId}-fill`}
          style={{ width: basisPointsWidth(clamped) }}
        />
      </span>
      <span className="world-meter__value" data-testid={`${testId}-value`}>
        {formatBasisPoints(clamped)}
      </span>
    </span>
  );
}
