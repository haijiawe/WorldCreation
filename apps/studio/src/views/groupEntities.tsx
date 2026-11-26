/**
 * 可展开的分组个体列表（JOB-0119）。
 *
 * 物资页与地点内部页都要把「按作品 / 作物 / 品种折起来的分组行」点开，看这一组里
 * 到底有哪几个个体。两处读的是同一份数据（地点行的 entities），用的是同一条规则
 * （按 entity_kind + group_code 配对），所以做成同一个组件，免得两边各写一套、日后
 * 各说各话。
 *
 * 三条约束：
 *
 * 1. 展开状态只在本组件里（纯前端 state）：不发 IPC、不进全局 store。收起是默认态。
 * 2. 收起时只显示调用方给的汇总文案——那正是分组行原本的样子，展开不该改变读法。
 * 3. 展开由原生 `<button>` 承载，`aria-expanded` 跟着状态走：Tab 能到、回车能开，
 *    读屏能念出「已展开 / 已收起」。这一组一个个体都没有时不渲染按钮——点不出东西
 *    的按钮比没有按钮更误导。
 */
import { useState } from 'react';

import './layers.css';

/** 一件可以列进分组里的个体。字段名与契约的 `MaterialEntityRow` 对齐。 */
export interface GroupEntity {
  readonly id: string;
  readonly label: string;
  readonly note: string;
}

/** 分组行上用来配对的最小形状：只要求组件需要的这五个字段。 */
export interface GroupedEntityRow {
  readonly entity_id: string;
  readonly entity_kind: string;
  readonly label: string;
  readonly note: string;
  readonly group_code: number;
}

/**
 * 从地点行的 entities 里挑出属于某一组的个体。
 *
 * 同时按 kind 与 group_code 配对：作品 id、作物 id、品种 id 各自从 0 开始编号，
 * 只看 group_code 会把「作品 1 号」和「作物 1 号」混进同一组。
 */
export function entitiesOfGroup(
  rows: readonly GroupedEntityRow[] | null | undefined,
  kind: string,
  code: number,
): readonly GroupEntity[] {
  const list = Array.isArray(rows) ? rows : [];
  return list
    .filter((row) => row.entity_kind === kind && row.group_code === code)
    .map((row) => ({ id: row.entity_id, label: row.label, note: row.note }));
}

export interface GroupEntitiesProps {
  /** 组件的 testid；内部的按钮与列表在它后面接 `-toggle` / `-members` / `-member-<id>`。 */
  readonly testId: string;
  /** 这一组的名字（「粮仓」「小麦」「黄牛」），用于按钮的可达名。 */
  readonly groupName: string;
  /** 收起时显示的汇总文案，与分组行原来的写法一致。 */
  readonly summary: string;
  /** 已经按 group_code 挑好的个体。 */
  readonly members: readonly GroupEntity[];
  /** 点某个个体要做什么；不给就只列出来、不可点。 */
  readonly onPick?: (entity: GroupEntity) => void;
}

export function GroupEntities({
  testId,
  groupName,
  summary,
  members,
  onPick,
}: GroupEntitiesProps) {
  const [open, setOpen] = useState(false);

  // 没有个体：只留汇总文案，不渲染按钮。
  if (members.length === 0) {
    return (
      <span className="group-entities" data-testid={testId}>
        <span className="group-entities__summary">{summary}</span>
      </span>
    );
  }

  return (
    <div className="group-entities" data-testid={testId}>
      <button
        type="button"
        className="group-entities__toggle"
        aria-expanded={open}
        aria-label={`${groupName}：${open ? '收起个体' : `展开 ${members.length} 个个体`}`}
        data-testid={`${testId}-toggle`}
        onClick={() => setOpen((current) => !current)}
      >
        <span className="group-entities__summary">{summary}</span>
        <span className="group-entities__hint">
          {open ? '收起个体' : `${members.length} 个个体 ›`}
        </span>
      </button>
      {open ? (
        <ul className="group-entities__list" data-testid={`${testId}-members`}>
          {members.map((member) => (
            <li
              className="group-entities__item"
              key={member.id}
              data-testid={`${testId}-member-${member.id}`}
            >
              {onPick === undefined ? (
                <span className="group-entities__label">{member.label}</span>
              ) : (
                <button
                  type="button"
                  className="group-entities__label group-entities__label--button"
                  data-testid={`${testId}-pick-${member.id}`}
                  onClick={() => onPick(member)}
                >
                  {member.label}
                </button>
              )}
              {member.note.trim().length === 0 ? null : (
                <span className="group-entities__note">（{member.note}）</span>
              )}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
