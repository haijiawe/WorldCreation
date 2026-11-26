/**
 * 删除控件 —— 一个禁用的按钮，加一句说得清的理由：宿主没有删除命令。
 *
 * 理由来自源码，不是猜测（都在本仓库里，行号可直接核对）：
 *
 *   * `apps/studio/src-tauri/src/lib.rs:176` 是 `.invoke_handler(tauri::generate_handler![`，命令表
 *     到 `:204` 的 `])` 结束，一共 27 条。其中与卡片有关的只有 `:188` `create_character_card`、
 *     `:189` `get_character_card`、`:190` `list_character_cards`、`:191` `export_character_card`、
 *     `:192` `import_character_card`、`:193` `export_world_card`、`:194` `import_world_card`。
 *     **整张表没有 `delete_character_card`**，也没有 `remove_*` / `discard_*`。
 *   * `crates/app-api/src/export/cards/ops.rs` 与之一致：它只有 `create_character_card:49`、
 *     `get_character_card:101`、`list_character_cards:138`、`export_character_card:175`、
 *     `import_character_card:228`、`export_world_card:274`、`import_world_card:317`，
 *     **没有一个函数删除卡片**。
 *
 * 为什么写成常量而不是运行时探测：Tauri 的命令集在编译期就固定了，webview 没有内省 API。探测只能
 * 是 `invoke('delete_character_card')` 再读“命令不存在”的报错——那正好是任务里禁止的“假按钮”，而且
 * 按钮状态会依赖一次可能因无关原因失败的往返。下面的 `disabled` 是对上面源码的陈述。等命令真的注册了，
 * 这个控件需要一个客户端方法和一个处理函数；在那之前留一个“capability = false”的开关只会让同一个事实
 * 有两个家，而哪天开关被改成 `true` 却没处理函数，就会得到一个点了没反应的按钮。
 *
 * 为什么把手工删除写清楚：一个禁用到底的按钮是死路。卡片是导出制品
 * （`worlds/<world_id>/cards/character-<card_id>/`，见 `crates/app-api/src/export/cards/artifact.rs:6-10`），
 * 不是存档状态（`crates/app-api/src/export/cards/mod.rs:3-4`），所以手工删目录是真实可行的恢复手段；
 * 而且列表只遍历、从不创建也从不修复 `cards/`（`ops.rs:122-125`），删掉之后重读，这张卡就不再出现——
 * 没有需要额外清理的索引。
 */

/** 这个控件本该调用的命令。留成名字是为了让“缺了哪条注册”可被 grep 到。 */
export const DELETE_CARD_COMMAND = 'delete_character_card';

export interface CardDeleteControlProps {
  readonly worldId: string;
  /** 选中的卡。只用来拼出“手工要删哪个目录”，与任何写入无关。 */
  readonly cardId?: string;
}

export function CardDeleteControl({ worldId, cardId }: CardDeleteControlProps) {
  const directory =
    cardId === undefined
      ? 'worlds/<world_id>/cards/character-<card_id>/'
      : `worlds/${worldId}/cards/character-${cardId}/`;

  return (
    <div className="card-delete" data-testid="card-delete">
      <button
        type="button"
        data-testid="card-delete-button"
        disabled
        aria-describedby="card-delete-reason"
      >
        删除这张卡
      </button>

      <p className="panel__note" id="card-delete-reason" data-testid="card-delete-reason">
        删不了：宿主还没有注册删除命令。命令表在 <code>apps/studio/src-tauri/src/lib.rs:176-204</code>
        ，一共 27 条，卡片相关的只有 create / get / list / export / import / export_world_card /
        import_world_card，<strong>没有</strong> <code>{DELETE_CARD_COMMAND}</code>
        ；<code>crates/app-api/src/export/cards/ops.rs</code> 里也没有任何删除函数。所以这个按钮一直是
        <strong>禁用</strong>的 —— 不是没选卡片，不是权限问题，也不是功能坏了，是真的没有东西可调用。
      </p>

      <div className="panel__note" data-testid="card-delete-workaround">
        <p>现在要删只能手工删目录，分三步：</p>
        <ol className="card-delete__steps" data-testid="card-delete-steps">
          <li>
            找到这张卡的目录：<code data-testid="card-delete-directory">{directory}</code>
            。卡片是<strong>目录</strong>，不是一个文件。
          </li>
          <li>
            整个目录删掉。里面有 <code>card.json</code>（卡片本体）和 <code>manifest.json</code>
            （清单，逐文件列 sha256，目录因此是可核对的封闭制品）。别只删 <code>card.json</code>
            ：半删的目录下次读取只会显示成“读不出这张卡”。
          </li>
          <li>
            回到这个面板点一次「重读」。列表只扫描 <code>cards/</code> 下的 <code>character-*</code>
            目录，不会重建也不会修复它，所以删掉的卡不会再出现，也不需要另清索引。
          </li>
        </ol>
        <p>
          这样删不影响世界：卡片是导出物，不在存档里，删目录不改世界状态、不改 tick、不改存档。
        </p>
      </div>
    </div>
  );
}
