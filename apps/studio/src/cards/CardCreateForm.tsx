/**
 * 创建表单——CAP-079 缺失的入口（JOB-0052）。
 *
 * 在那批之前宿主注册了 `create_character_card`，却没有页面能到达它：一张卡
 * 只有在别的工具手写 `cards/` 时才会出现。十八条 IPC command 里有七条
 * 没有调用点；这一条让另外六条变得没有意义，因为你无法读取、
 * 导出或导入一张自己造不出的卡。
 *
 * 表单为何在发送前先校验：宿主会重新校验一切，所以这不是
 * 安全边界。这是延迟与清晰度的边界——`REASON_CARD_NAME_TOO_LONG` 是
 * 宿主的答案，但一个敲了 200 字节的用户值得在自己输入的那个字段里看到它，
 * 而且字节上限是 UTF-8（`String::len()`），正是按字符数统计会
 * 对中文名算错的那种情况。上限本身不写在这里：它们来自
 * `cardLimits.ts`，铸卡表单（`CardEditForm.tsx`）也读它，因此两个表单与
 * 传输层对“太长”不会各说各话。
 *
 * 为何成功时报结果而不关闭：卡片 id 由内容派生，所以报告里的
 * `card_id` 是第一次有人能叫出刚做出来的那张卡。父组件
 * 从这份报告重载列表；本组件不假装知道列表现在有什么。
 */
import { useState } from 'react';

import type { CharacterCardReport, CardsClient } from './client';
import type { CardCreateValues } from './cardDraft';
import { EMPTY_VALUES, draftFrom } from './cardDraft';
import type { DraftFieldChange } from './CardDraftFields';
import { CardDraftFields } from './CardDraftFields';
import { explainCardCreateError } from './errors';

/**
 * 草稿词汇从 `cardDraft.ts` 再导出，好让本文件保持铸卡表单出现
 * 之前的接口面：既有调用点与测试都从这里导入 `splitTags`、`draftFrom` 与
 * `CardCreateValues`，不设再导出就搬走它们，会毫无收益地
 * 打断这些导入。`cardDraft.ts` 是唯一的定义。
 */
export { draftFrom, splitTags } from './cardDraft';
export type { CardCreateValues, CreatedBy } from './cardDraft';

export interface CardCreateFormProps {
  readonly client: CardsClient;
  readonly worldId: string;
  /** 创建成功后以宿主的报告调用，好让列表重新读取。 */
  readonly onCreated: (report: CharacterCardReport) => void;
  /** * 可选的初始 `being_id`，好让表单日后能从 being 的行打开。 */
  readonly beingId?: string;
}

export function CardCreateForm({ client, worldId, onCreated, beingId }: CardCreateFormProps) {
  const [values, setValues] = useState<CardCreateValues>(EMPTY_VALUES);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [created, setCreated] = useState<CharacterCardReport | null>(null);

  const update: DraftFieldChange = (field) => (event) => {
    setValues((previous) => ({ ...previous, [field]: event.target.value }));
  };

  const submit = async (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (busy) {
      return;
    }
    setBusy(true);
    setFailure(null);
    setCreated(null);
    try {
      const report = await client.createCard({ worldId, draft: draftFrom(values, beingId) });
      setCreated(report);
      // 成功后清空表单是故意的：留着文本会招来第二次一模一样的
      // 提交，而卡片 id 由内容派生，第二次提交就是同一张卡。
      setValues(EMPTY_VALUES);
      onCreated(report);
    } catch (error) {
      const explained = explainCardCreateError(error);
      setFailure(`${explained.title}：${explained.explanation}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="card-create" data-testid="card-create-form" onSubmit={submit}>
      <h3>写一张角色卡</h3>
      <p className="panel__note">
        角色卡是<strong>导出物</strong>：写进 <code>worlds/&lt;world_id&gt;/cards/</code>
        ，不参与模拟、不进存档。卡号由内容派生，所以同样的正文只会得到同一张卡。
      </p>

      <CardDraftFields idPrefix="card-create" values={values} onChange={update} />

      <button type="submit" data-testid="card-create-submit" disabled={busy}>
        {busy ? '正在写入…' : '写入角色卡'}
      </button>

      {failure === null ? null : (
        <p className="panel__error" data-testid="card-create-error" role="alert">
          {failure}
        </p>
      )}

      {created === null ? null : (
        <p className="panel__note" data-testid="card-create-done">
          {/* 卡 id 由内容派生，因此第二份完全相同的草稿会找到同一件工件
              and the host reports `created: false`. Saying "已写入" then would claim a write that
              did not happen. */}
          {created.created ? '已写入' : '这张卡已经存在'}{' '}
          <code data-testid="card-create-done-id">{created.card_id}</code>
          {created.being_bound ? '，并已绑定到角色' : ''}
          {created.warnings.length === 0 ? '' : `（${created.warnings.length} 条提示）`}
        </p>
      )}
    </form>
  );
}
