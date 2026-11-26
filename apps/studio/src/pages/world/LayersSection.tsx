/**
 * 「分层」分区：把原来两个并列一级页签（现状 / 五层）收成「一个分区 + 两族」。
 *
 * ## 形状
 *
 * 1. 家族切换器（`role="radiogroup"`）：此刻的账本 / 事实日志。两族读的东西不同，
 *    必须先用一句话说清是哪一族，否则读者还是会盲点。
 * 2. 家族的说明（问题、命令、有哪几层、这一族独有的注意事项）。日志族的 coverage
 *    判决写在这里，因为「看不到」与「没有」的区别不是面板内部细节。
 * 3. 两个面板**都常驻挂载**，非活动那一族只切 `hidden`（与一级页签同一条约定：
 *    卸载会丢掉已读到的行并重发请求）。
 *
 * ## 为什么家族切换器不是第三个 tablist
 *
 * 用 tablist 表示「两族」会让它和面板内部那两条层选择行（各自也是 tablist）在
 * 语义上完全等价，键盘用户会遇到三层同形控件却不知道哪一层在换什么。改成
 * radiogroup 有两处实质差别：
 *
 * - 语义上它选的是「用哪一份数据」，不是「看哪一格内容」；
 * - 键盘上 radiogroup 的方向键**同时移动焦点与选中项**（APG），而 tablist 里
 *   方向键也这样，但两层叠在一起时读者会分不清自己刚刚换掉的是什么。
 *
 * 层仍然是面板自己的 tablist 说了算——那是唯一权威，不在本文件里重复实现。
 */
import { useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

import {
  DEFAULT_LAYER_FAMILY,
  LAYER_FAMILIES,
  layerFamily,
  layerLabelList,
  type LayerFamilyId,
} from './layers';

export interface LayersSectionProps {
  /** 账本族的内容（`StateViewPanel`），由世界页传进来以便注入 client 与 renderers。 */
  readonly stateFamily: ReactNode;
  /** 日志族的内容（`LayerViewPanel`）。 */
  readonly factFamily: ReactNode;
  /** 初始家族；缺省为账本族（读「现在」，与首屏判词同一立场）。 */
  readonly defaultFamily?: LayerFamilyId;
}

export function LayersSection({ stateFamily, factFamily, defaultFamily }: LayersSectionProps) {
  const [familyId, setFamilyId] = useState<LayerFamilyId>(defaultFamily ?? DEFAULT_LAYER_FAMILY);
  const family = layerFamily(familyId);
  const options = useRef<Array<HTMLButtonElement | null>>([]);

  /**
   * APG 的 radio group 键盘：方向键移动焦点**并**选中，首尾环绕，Home/End 跳首尾。
   *
   * 只吃掉方向键与 Home/End；空格与回车保留 button 的原生行为（原生 click 就是选中）。
   */
  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number): void => {
    const last = LAYER_FAMILIES.length - 1;
    let next: number;
    switch (event.key) {
      case 'ArrowRight':
      case 'ArrowDown':
        next = index >= last ? 0 : index + 1;
        break;
      case 'ArrowLeft':
      case 'ArrowUp':
        next = index <= 0 ? last : index - 1;
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = last;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = LAYER_FAMILIES[next];
    if (target === undefined) {
      return;
    }
    setFamilyId(target.id);
    options.current[next]?.focus();
  };

  return (
    <div className="world-layers" data-testid="panel-layers-section">
      <p className="panel__note" data-testid="layers-section-note">
        两族读的不是同一类东西：一族读 <code>world_state_view</code>（此刻的账本），
        另一族读 <code>world_layer_view</code>（事实日志的窗口）。先选一族，再由该族面板自己的层选择行
        决定看哪一层。
      </p>

      <div
        className="world-family"
        role="radiogroup"
        aria-label="分层家族"
        aria-describedby="world-family-hint"
        data-testid="layer-family-switch"
      >
        {LAYER_FAMILIES.map((entry, index) => {
          const checked = entry.id === familyId;
          return (
            <button
              key={entry.id}
              type="button"
              role="radio"
              aria-checked={checked}
              tabIndex={checked ? 0 : -1}
              className={
                checked ? 'world-family__option world-family__option--on' : 'world-family__option'
              }
              data-testid={`layer-family-${entry.id}`}
              data-checked={checked}
              ref={(node) => {
                options.current[index] = node;
              }}
              onClick={() => {
                setFamilyId(entry.id);
              }}
              onKeyDown={(event) => {
                handleKeyDown(event, index);
              }}
            >
              <span className="world-family__name">{entry.label}</span>
              <span className="world-family__count">{entry.layers.length} 层</span>
            </button>
          );
        })}
      </div>

      <p className="world-family__hint" id="world-family-hint" data-testid="layer-family-hint">
        家族决定「用哪一份数据」，层决定「看哪一格」。切换家族不会改变另一族的层选择，
        也不会丢失已读到的行。
      </p>

      <div className="world-family__detail" data-testid="layer-family-detail" data-family={family.id}>
        <p className="world-family__question" data-testid="layer-family-detail-question">
          {family.question}
        </p>
        <p className="world-family__layers" data-testid="layer-family-detail-layers">
          本族的层：{layerLabelList(family)}（共 {family.layers.length} 层，读{' '}
          <code>{family.reads}</code>）
        </p>
      </div>

      {/*
       * 注意事项单独一行而不是塞进上面的说明：日志族的 coverage 判决是「可能看不到」，
       * 与账本族的「读到什么就是什么」不是同一种口气，混在一段里会被读漏。
       */}
      <p className="world-notice world-notice--info" data-testid="layer-family-caveat">
        {family.caveat}
      </p>

      {/*
       * 两族都常驻挂载：非活动那一族只切 hidden。
       * 与一级页签同一条约定——卸载会丢掉已读到的行，并让下一次切回来重新发一次请求。
       */}
      <div hidden={familyId !== 'state'} data-testid="layer-family-panel-state">
        {stateFamily}
      </div>
      <div hidden={familyId !== 'fact'} data-testid="layer-family-panel-fact">
        {factFamily}
      </div>
    </div>
  );
}
