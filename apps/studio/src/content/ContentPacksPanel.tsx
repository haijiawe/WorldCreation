/**
 * 内容包管理页（JOB-0106）：把 10 条内容包命令摆成一张能用的表。
 *
 * # 这一页回答什么问题
 *
 * 「我手上有哪些内容包、它们能不能载入、每个包里到底装了什么」。所以列表按包给出
 * 文件数、字节数、来源与**是否可载入**三件事；读不成包的目录单独列在 rejected 区，
 * 带着宿主给的原因，而不是让整次列表失败。
 *
 * # 是否可载入是怎么知道的
 *
 * 列表只给摘要（`ContentPackSummary`），摘要里没有「三份内容摘要对不对得上」。所以列表
 * 读回之后，对每个包再读一次 `read_content_pack`，用它的 `verification.matches` 判定：
 * 一致是「可载入」，不一致是「不可载入」，读失败是「未校验」。补读失败只让那一行显示
 * 「未校验」，不影响其它行——一页里有一个包坏了，不该让人看不见剩下的包。
 *
 * # 写操作的位置
 *
 * 新建/克隆/导入作用在「还没有的东西」上，所以放在页面级操作区；校验、导出、删除、
 * 建世界都作用在**某一个**包上，所以放在打开那个包之后的详情子面板里。这样界面上不会
 * 出现「点了删除，删的却是上一次选中的包」这种歧义。
 *
 * # 删除为什么不问 window.confirm
 *
 * 原生 `confirm` 在 WebView 里会阻塞整个页面、无法用样式表达「删的是哪个包」，在测试里
 * 也没法点。这里改成行内两步：第一次点「删除」把按钮换成「确认删除 / 取消」，第二次才发命令。
 *
 * # 文档编辑（JOB-0113）
 *
 * 详情里的文件清单每一行可点开，编辑区里就是那份文档的原样全文。「保存」走
 * `write_content_pack_file`：宿主先验路径、再解析 JSON、再在临时副本上跑结构/物质/配方图
 * 三关，全过了才落盘并重算 manifest.json 里这一行的 sha256 与字节数，最后回读自检。所以
 * 一次保存改的是两份文件——文档与清单——这也是表格里要写明「保存会重算摘要」的原因。
 *
 * manifest.json 本身只读：它的摘要只能由工具算出来，手改会让三份摘要立刻对不上。
 */
import { useCallback, useEffect, useState } from 'react';

import type {
  ContentPackArchiveReport,
  ContentPackDetail,
  ContentPackList,
  ContentPackVerification,
  CreatedWorldReport,
} from '@worldcreation/contracts';

import { FailureCard } from '../pages/panelStates';
import { type RulesetOption } from './rulesets';
import {
  PACK_MANIFEST_NAME,
  REASON_PACK_FILE_CHANGED_SINCE_OPEN,
  describeBytes,
  describeOrigin,
  explainContentPackError,
  type ContentPackClient,
  type ContentPackFailure,
  type ContentPackSource,
} from './client';
import './content.css';

/** 失败卡与各测试锚点的命名空间。 */
const PANEL = 'content-packs';

/**
 * 宿主的十一种世界档案（`Archetype::ALL`，名字是线上 id，标签取它自己的中文默认名）。
 *
 * 写死在这里是因为它属于**契约**：宿主加一种档案时前端要跟着加一行，而不是让用户
 * 自由输入一个字符串再换回 "unknown archetype"。顺序按 `Archetype::ALL` 保留。
 */
const ARCHETYPES: readonly { readonly id: string; readonly label: string }[] = [
  { id: 'realistic_earth', label: '类地世界（realistic_earth）' },
  { id: 'high_fantasy', label: '高魔世界（high_fantasy）' },
  { id: 'low_fantasy', label: '低魔世界（low_fantasy）' },
  { id: 'science_fiction', label: '科幻世界（science_fiction）' },
  { id: 'dying_earth', label: '垂死世界（dying_earth）' },
  { id: 'ocean_world', label: '海洋世界（ocean_world）' },
  { id: 'desert_world', label: '沙漠世界（desert_world）' },
  { id: 'ice_world', label: '冰封世界（ice_world）' },
  { id: 'jungle_world', label: '丛林世界（jungle_world）' },
  { id: 'binary_star', label: '双星世界（binary_star）' },
  { id: 'custom', label: '自定义世界（custom）' },
];

/** 列表里一行的「是否可载入」：true 可载入、false 不可载入、null 还没校验过。 */
type Loadable = boolean | null;

/**
 * 编辑区里的那份文档。
 *
 * original 是磁盘上那一份（「还原」回到它），draft 是编辑区里这一份；两者不同就是有未保存
 * 的修改。sha256 与 bytes 是磁盘上那一行的摘要，保存成功后换成新值——界面显示的是磁盘的
 * 事实，不是草稿的推测。
 */
interface EditingDocument {
  readonly path: string;
  readonly original: string;
  readonly draft: string;
  readonly sha256: string;
  readonly bytes: string;
}

/** 编辑区行内显示的一段问题：标题 + 宿主原话 + 怎么办。 */
interface InlineProblem {
  readonly title: string;
  readonly detail: string;
  readonly recovery: string;
  /**
   * 「这份文档在打开后被别处改过」这一类：问题框里要额外给一个「重新读取」。
   *
   * 只有冲突才置位。别的失败（JSON 不合法、结构校验不过）重读没有意义——草稿才是问题所在。
   */
  readonly stale?: boolean;
}

/** 把一次失败压成行内那三行：宿主的中文原因原样带过来，不改写。 */
function inlineProblemOf(failure: ContentPackFailure): InlineProblem {
  return { title: failure.title, detail: failure.detail, recovery: failure.recovery };
}

function loadableBadge(loadable: Loadable): { readonly text: string; readonly className: string } {
  if (loadable === true) {
    return { text: '可载入', className: 'badge badge--alive' };
  }
  if (loadable === false) {
    return { text: '不可载入', className: 'badge badge--dead' };
  }
  return { text: '未校验', className: 'badge badge--warn' };
}

export interface ContentPacksPanelProps {
  /** 注入缝：应用传 Tauri 实现，测试传桩。 */
  readonly client: ContentPackClient;
}

export function ContentPacksPanel({ client }: ContentPacksPanelProps) {
  const [list, setList] = useState<ContentPackList | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadFailure, setLoadFailure] = useState<ContentPackFailure | null>(null);
  /** 每个包的「是否可载入」，key 是 pack_id；补读失败的包不在表里（即「未校验」）。 */
  const [loadable, setLoadable] = useState<Record<string, Loadable>>({});

  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<ContentPackFailure | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<ContentPackDetail | null>(null);
  const [verification, setVerification] = useState<ContentPackVerification | null>(null);
  const [archive, setArchive] = useState<ContentPackArchiveReport | null>(null);
  const [worldReport, setWorldReport] = useState<CreatedWorldReport | null>(null);
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);

  // 文档编辑（JOB-0113）：一份文档的编辑区、它的行内问题，以及正在读/写的那一步。
  const [editing, setEditing] = useState<EditingDocument | null>(null);
  const [editorProblem, setEditorProblem] = useState<InlineProblem | null>(null);
  const [editorBusy, setEditorBusy] = useState<string | null>(null);

  // 表单：新建/克隆、导入、导出、建世界各一组。受控是因为要在本地先把规则讲清楚。
  const [newPackId, setNewPackId] = useState('');
  const [importSource, setImportSource] = useState('');
  const [importPackId, setImportPackId] = useState('');
  const [exportDestination, setExportDestination] = useState('');
  const [archetype, setArchetype] = useState<string>(ARCHETYPES[0]?.id ?? 'realistic_earth');
  const [seed, setSeed] = useState('1');
  const [worldName, setWorldName] = useState('');
  /** 这个包里可以点名的规则集；空数组就是「包没提供预设」。 */
  const [rulesets, setRulesets] = useState<readonly RulesetOption[]>([]);
  /** 当前选中的规则集 id；空串表示不选，按包自己的 rules 段。 */
  const [rulesetChoice, setRulesetChoice] = useState('');

  /**
   * 读列表，再逐个补读校验结果。
   *
   * 补读是「尽力而为」：单个包读失败只把它标成「未校验」，不让整页进错误态——
   * 一个坏包不该把其它好包一起藏起来。
   */
  const load = useCallback(async () => {
    setLoading(true);
    setLoadFailure(null);
    try {
      const answer = await client.list();
      setList(answer);
      const entries = await Promise.all(
        answer.packs.map(async (pack) => {
          try {
            const read = await client.read(pack.pack_id);
            return [pack.pack_id, read.verification.matches] as const;
          } catch {
            return [pack.pack_id, null] as const;
          }
        }),
      );
      setLoadable(Object.fromEntries(entries));
    } catch (error) {
      setList(null);
      setLoadable({});
      setLoadFailure(explainContentPackError(error));
    } finally {
      setLoading(false);
    }
  }, [client]);

  useEffect(() => {
    void load();
  }, [load]);

  /** 跑一个写/读操作：统一置忙、统一翻译失败、成功后给一句人话。 */
  const run = useCallback(
    async (label: string, action: () => Promise<string | null>): Promise<boolean> => {
      setBusy(label);
      setFailure(null);
      setNotice(null);
      try {
        const message = await action();
        if (message !== null) {
          setNotice(message);
        }
        return true;
      } catch (error) {
        setFailure(explainContentPackError(error));
        return false;
      } finally {
        setBusy(null);
      }
    },
    [],
  );

  const openPack = useCallback(
    async (packId: string) => {
      setSelectedId(packId);
      setDetail(null);
      setVerification(null);
      setArchive(null);
      setWorldReport(null);
      setPendingDelete(null);
      setExportDestination('');
      setEditing(null);
      setEditorProblem(null);
      await run(`read:${packId}`, async () => {
        const answer = await client.read(packId);
        setDetail(answer);
        return `已读取内容包 ${packId}：清单里有 ${String(answer.files.length)} 个文件`;
      });
    },
    [client, run],
  );

  const createPack = useCallback(
    async (source: ContentPackSource) => {
      const label = source === 'blank' ? '新建空白包' : '克隆内置包';
      const packId = newPackId.trim();
      await run(`create:${source}`, async () => {
        const answer = await client.create({ packId, source });
        setNewPackId('');
        await load();
        setSelectedId(answer.summary.pack_id);
        setDetail(answer);
        return `${label}成功：${answer.summary.pack_id}（${String(answer.summary.file_count)} 个文件）`;
      });
    },
    [client, load, newPackId, run],
  );

  const importPack = useCallback(async () => {
    await run('import', async () => {
      const answer = await client.importArchive({
        source: importSource.trim(),
        packId: importPackId.trim() === '' ? null : importPackId.trim(),
      });
      setImportSource('');
      setImportPackId('');
      await load();
      setSelectedId(answer.summary.pack_id);
      setDetail(answer);
      return `导入成功：${answer.summary.pack_id}（${String(answer.summary.file_count)} 个文件）`;
    });
  }, [client, importPackId, importSource, load, run]);

  const verifyPack = useCallback(
    async (packId: string) => {
      await run(`verify:${packId}`, async () => {
        const answer = await client.verify(packId);
        setVerification(answer);
        setLoadable((current) => ({ ...current, [packId]: answer.matches }));
        return answer.matches
          ? `校验通过：${packId} 的三份摘要一致`
          : `校验未通过：${packId} 的摘要对不上，原因见校验结果`;
      });
    },
    [client, run],
  );

  const exportPack = useCallback(
    async (packId: string) => {
      await run(`export:${packId}`, async () => {
        const answer = await client.exportArchive({
          packId,
          destination: exportDestination.trim(),
        });
        setArchive(answer);
        return `已导出到 ${answer.archive_path}（${describeBytes(answer.bytes_written)}）`;
      });
    },
    [client, exportDestination, run],
  );

  const deletePack = useCallback(
    async (packId: string) => {
      await run(`delete:${packId}`, async () => {
        const removed = await client.remove(packId);
        setPendingDelete(null);
        setDetail(null);
        setSelectedId(null);
        setVerification(null);
        setEditing(null);
        setEditorProblem(null);
        await load();
        return `已删除内容包 ${removed.pack_id}`;
      });
    },
    [client, load, run],
  );

  /** 当前打开的那个包；换包时要重新读它的规则集清单。 */
  const selectedPackId = detail?.summary.pack_id ?? '';

  /**
   * 换包就重读规则集清单，并把上一包的选择清空。
   *
   * 读失败只让下拉框只剩「不选」这一项，不把整页变成失败态：用户包没有
   * `templates/rulesets.json` 是常态（那份文档是 JOB-0121 才加的）。
   */
  useEffect(() => {
    setRulesetChoice('');
    if (selectedPackId === '') {
      setRulesets([]);
      return;
    }
    let cancelled = false;
    void (async () => {
      try {
        const options = await client.readRulesets(selectedPackId);
        if (!cancelled) {
          setRulesets(options);
        }
      } catch {
        if (!cancelled) {
          setRulesets([]);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [client, selectedPackId]);

  const buildWorld = useCallback(
    async (packId: string) => {
      await run(`world:${packId}`, async () => {
        const answer = await client.createWorld({
          archetype,
          seed: seed.trim(),
          name: worldName.trim() === '' ? null : worldName.trim(),
          contentPack: packId,
          ruleset: rulesetChoice === '' ? null : rulesetChoice,
        });
        setWorldReport(answer);
        return `已用 ${packId} 建出新世界 ${answer.name}`;
      });
    },
    [archetype, client, rulesetChoice, run, seed, worldName],
  );

  /** 读一份文档进编辑区；成功后草稿与原文都是磁盘上的那一份。 */
  const loadDocument = useCallback(
    async (packId: string, path: string) => {
      setEditorBusy(`read:${path}`);
      setEditorProblem(null);
      try {
        const answer = await client.readFile(packId, path);
        setEditing({
          path,
          original: answer.content,
          draft: answer.content,
          sha256: answer.sha256,
          bytes: answer.bytes,
        });
        setNotice(`已读取 ${path}：${describeBytes(answer.bytes)}`);
      } catch (error) {
        setEditing(null);
        setEditorProblem(inlineProblemOf(explainContentPackError(error)));
      } finally {
        setEditorBusy(null);
      }
    },
    [client],
  );

  /**
   * 点开一份文档。
   *
   * 有未保存的修改时拒绝切换：编辑区只有一份，悄悄换掉等于把别人刚敲的字丢掉。
   */
  const openDocument = useCallback(
    async (packId: string, path: string) => {
      if (editing !== null && editing.path !== path && editing.draft !== editing.original) {
        setEditorProblem({
          title: '还有未保存的修改',
          detail: `${editing.path} 的编辑区内容与磁盘不一致`,
          recovery: '先「保存」或「还原」，再打开别的文档。',
        });
        return;
      }
      if (editing !== null && editing.path === path) {
        return;
      }
      await loadDocument(packId, path);
    },
    [editing, loadDocument],
  );

  /** 保存草稿：宿主校验通过才落盘，成功后按回读到的详情刷新详情与列表。 */
  const saveDocument = useCallback(
    async (packId: string) => {
      if (editing === null) {
        return;
      }
      const path = editing.path;
      const content = editing.draft;
      // 打开时记下的那一份摘要：保存时原样带上，宿主据此判断这份文档有没有被别处改过。
      const expectedSha256 = editing.sha256;
      setEditorBusy(`write:${path}`);
      setEditorProblem(null);
      try {
        const answer = await client.writeFile({ packId, path, content, expectedSha256 });
        setDetail(answer.detail);
        setVerification(answer.detail.verification);
        setLoadable((current) => ({ ...current, [packId]: answer.detail.verification.matches }));
        setEditing({
          path,
          original: content,
          draft: content,
          sha256: answer.file.sha256,
          bytes: answer.file.bytes,
        });
        setNotice(
          `已保存 ${path}：${describeBytes(answer.file.bytes)}，新摘要 ${answer.file.sha256}`,
        );
        // 包的字节数与文件数都变了，列表那边也跟着重读一次。
        await load();
      } catch (error) {
        // 失败时不动草稿：作者刚敲的内容还在，磁盘上那份也确实没变。
        const failure = explainContentPackError(error);
        const problem = inlineProblemOf(failure);
        // 「打开之后被别处改过」要额外给一个「重新读取」：这一条重试没有意义，
        // 只有把磁盘现状与新的摘要拉进编辑区才能继续。别的失败不置位。
        setEditorProblem(
          failure.reason === REASON_PACK_FILE_CHANGED_SINCE_OPEN
            ? { ...problem, stale: true }
            : problem,
        );
      } finally {
        setEditorBusy(null);
      }
    },
    [client, editing, load],
  );

  /** 还原：把草稿退回磁盘上的那一份，不发任何命令。 */
  const revertDocument = useCallback(() => {
    setEditing((current) =>
      current === null ? null : { ...current, draft: current.original },
    );
    setEditorProblem(null);
  }, []);

  /** 重新读取：丢掉草稿，按磁盘现状重读这一份。 */
  const rereadDocument = useCallback(
    async (packId: string) => {
      if (editing === null) {
        return;
      }
      await loadDocument(packId, editing.path);
    },
    [editing, loadDocument],
  );

  const editorDirty = editing !== null && editing.draft !== editing.original;

  const shownVerification = verification ?? detail?.verification ?? null;

  return (
    <section className="panel" data-testid="panel-content-packs" aria-busy={busy !== null}>
      <header className="content__head">
        <h2>内容包</h2>
        <button
          type="button"
          className="button"
          data-testid={`${PANEL}-reload`}
          onClick={() => {
            void load();
          }}
          disabled={loading}
        >
          刷新列表
        </button>
      </header>
      <p className="panel__note">
        内容包是造世界的输入：数据目录下的每个包就是一个目录，目录名就是 <code>pack_id</code>
        （只允许 ASCII 字母、数字、连字符与下划线，最长 64 字节）。这里的每个按钮都对应一条宿主命令，
        界面不改写任何文件——新建、导入、导出、删除、校验全部由宿主执行。
      </p>

      {loading ? (
        <p className="panel__state" data-testid={`${PANEL}-loading`} aria-live="polite">
          正在读取内容包列表，并逐个补读校验结果……
        </p>
      ) : null}

      {loadFailure === null ? null : (
        <FailureCard
          panel={PANEL}
          failure={loadFailure}
          onReload={() => {
            void load();
          }}
        />
      )}

      {busy === null ? null : (
        <p className="hint" data-testid={`${PANEL}-busy`} aria-live="polite">
          正在处理：{busy}……
        </p>
      )}

      {notice === null ? null : (
        <p className="hint" data-testid={`${PANEL}-notice`} aria-live="polite">
          {notice}
        </p>
      )}

      {failure === null ? null : (
        <FailureCard
          panel={`${PANEL}-action`}
          failure={failure}
          onReload={() => {
            setFailure(null);
          }}
        />
      )}

      {list !== null && !loading && list.packs.length === 0 && list.rejected.length === 0 ? (
        <div className="panel__state" data-testid={`${PANEL}-empty`}>
          <p>数据目录里还没有任何内容包。</p>
          <p className="hint">
            下面可以新建一个空白包，或者把内置包克隆成一份可以改自己内容的用户包。
          </p>
        </div>
      ) : null}

      {list !== null && list.packs.length > 0 ? (
        <ul className="rows" data-testid={`${PANEL}-list`}>
          {list.packs.map((pack) => {
            const badge = loadableBadge(loadable[pack.pack_id] ?? null);
            const selected = selectedId === pack.pack_id;
            return (
              <li
                key={pack.pack_id}
                className="rows__item"
                data-readable={loadable[pack.pack_id] === false ? 'false' : 'true'}
                data-selected={selected ? 'true' : 'false'}
                data-testid={`${PANEL}-row-${pack.pack_id}`}
              >
                <div className="rows__head">
                  <span className="rows__title">
                    <code>{pack.pack_id}</code>
                  </span>
                  <span className={badge.className} data-testid={`${PANEL}-loadable-${pack.pack_id}`}>
                    {badge.text}
                  </span>
                </div>
                <p className="rows__meta">
                  {describeOrigin(pack.origin)} · 数据集版本 {pack.dataset_version} ·{' '}
                  {pack.file_count} 个文件 · {describeBytes(pack.total_bytes)}
                </p>
                <p className="rows__meta">
                  内容摘要 <code>{pack.content_hash}</code>
                </p>
                <div className="rows__check">
                  <button
                    type="button"
                    className="button"
                    data-testid={`${PANEL}-open-${pack.pack_id}`}
                    onClick={() => {
                      void openPack(pack.pack_id);
                    }}
                    disabled={busy !== null}
                  >
                    打开这个包
                  </button>
                  <button
                    type="button"
                    className="button button--ghost"
                    data-testid={`${PANEL}-verify-${pack.pack_id}`}
                    onClick={() => {
                      void verifyPack(pack.pack_id);
                    }}
                    disabled={busy !== null}
                  >
                    只校验
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      ) : null}

      {list !== null && list.rejected.length > 0 ? (
        <section className="panel__error" data-testid={`${PANEL}-rejected`}>
          <h3>读不成包的目录（{list.rejected.length}）</h3>
          <p className="hint">
            这些目录在数据目录里，但读不出一个可用的内容包，所以标记为<strong>不可载入</strong>。
            它们不影响上面那些能用的包；修好目录之后刷新即可重新检查。
          </p>
          <ul className="rows">
            {list.rejected.map((item) => (
              <li
                key={item.pack_id}
                className="rows__item"
                data-readable="false"
                data-testid={`${PANEL}-rejected-${item.pack_id}`}
              >
                <div className="rows__head">
                  <span className="rows__title">
                    <code>{item.pack_id}</code>
                  </span>
                  <span className="badge badge--dead">不可载入</span>
                </div>
                <p className="rows__meta" data-testid={`${PANEL}-rejected-reason-${item.pack_id}`}>
                  {item.message.trim() === '' ? '宿主没有给出原因，只说明这个目录读不出内容包。' : item.message}
                </p>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {detail === null ? null : (
        <section className="panel" data-testid={`${PANEL}-detail`}>
          <header className="content__head">
            <h3>
              文件清单：<code>{detail.summary.pack_id}</code>
            </h3>
            <button
              type="button"
              className="button button--ghost"
              data-testid={`${PANEL}-detail-close`}
              onClick={() => {
                setSelectedId(null);
                setDetail(null);
                setVerification(null);
                setArchive(null);
                setWorldReport(null);
                setPendingDelete(null);
                setEditing(null);
                setEditorProblem(null);
              }}
            >
              收起
            </button>
          </header>

          <dl className="facts">
            <div className="facts__row">
              <dt>来源</dt>
              <dd data-testid={`${PANEL}-detail-origin`}>{describeOrigin(detail.summary.origin)}</dd>
            </div>
            <div className="facts__row">
              <dt>数据集版本</dt>
              <dd>{detail.summary.dataset_version}</dd>
            </div>
            <div className="facts__row">
              <dt>文件数 / 总字节</dt>
              <dd data-testid={`${PANEL}-detail-size`}>
                {detail.summary.file_count} 个文件 · {describeBytes(detail.summary.total_bytes)}
              </dd>
            </div>
            <div className="facts__row">
              <dt>内容摘要</dt>
              <dd className="facts__path">
                <code>{detail.summary.content_hash}</code>
              </dd>
            </div>
          </dl>

          {detail.files.length === 0 ? (
            <p className="hint" data-testid={`${PANEL}-detail-empty`}>
              清单里没有文件：这个包是空的，用它建出来的世界不会有任何内容。
            </p>
          ) : (
            <div className="facts">
              <table className="facts__table facts__table--compact" data-testid={`${PANEL}-files`}>
                <thead>
                  <tr>
                    <th scope="col">路径</th>
                    <th scope="col">sha256</th>
                    <th scope="col">字节</th>
                    <th scope="col">编辑</th>
                  </tr>
                </thead>
                <tbody>
                  {detail.files.map((file) => (
                    <tr key={file.path} data-testid={`${PANEL}-file-${file.path}`}>
                      <th scope="row">
                        <code>{file.path}</code>
                      </th>
                      <td>
                        <code>{file.sha256}</code>
                      </td>
                      <td className="facts__u64">{file.bytes}</td>
                      <td className="content__file-edit">
                        {file.path === PACK_MANIFEST_NAME ? (
                          <span
                            className="hint"
                            data-testid={`${PANEL}-file-readonly-${file.path}`}
                          >
                            只读：摘要由工具重算
                          </span>
                        ) : (
                          <>
                            <button
                              type="button"
                              className="button button--ghost"
                              data-testid={`${PANEL}-file-edit-${file.path}`}
                              onClick={() => {
                                void openDocument(detail.summary.pack_id, file.path);
                              }}
                              disabled={busy !== null || editorBusy !== null}
                            >
                              {editing !== null && editing.path === file.path ? '正在编辑' : '编辑'}
                            </button>
                            <span
                              className="hint"
                              data-testid={`${PANEL}-file-digest-${file.path}`}
                            >
                              保存会重算摘要
                            </span>
                          </>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          {editing === null ? null : (
            <section className="content__editor" data-testid={`${PANEL}-editor`}>
              <header className="content__editor-head">
                <h3>
                  文档编辑：<code>{editing.path}</code>
                </h3>
                <span className="hint" data-testid={`${PANEL}-editor-digest-note`}>
                  保存后宿主会重算 manifest.json 里这一行的 sha256 与字节数
                </span>
              </header>
              <dl className="facts">
                <div className="facts__row">
                  <dt>磁盘上的摘要</dt>
                  <dd className="facts__path">
                    <code data-testid={`${PANEL}-editor-sha256`}>{editing.sha256}</code>
                  </dd>
                </div>
                <div className="facts__row">
                  <dt>磁盘上的字节</dt>
                  <dd className="facts__u64" data-testid={`${PANEL}-editor-bytes`}>
                    {editing.bytes}
                  </dd>
                </div>
                <div className="facts__row">
                  <dt>状态</dt>
                  <dd data-testid={`${PANEL}-editor-dirty`}>
                    {editorDirty ? '有未保存的修改' : '与磁盘一致'}
                  </dd>
                </div>
              </dl>
              <textarea
                className="content__editor-input"
                data-testid={`${PANEL}-editor-input`}
                aria-label={`文档 ${editing.path} 的文本`}
                value={editing.draft}
                spellCheck={false}
                onChange={(event) => {
                  const draft = event.target.value;
                  setEditing((current) =>
                    current === null ? null : { ...current, draft },
                  );
                }}
              />
              <div className="content__form">
                <button
                  type="button"
                  className="button"
                  data-testid={`${PANEL}-editor-save`}
                  onClick={() => {
                    void saveDocument(detail.summary.pack_id);
                  }}
                  disabled={editorBusy !== null || busy !== null || !editorDirty}
                >
                  保存
                </button>
                <button
                  type="button"
                  className="button button--ghost"
                  data-testid={`${PANEL}-editor-revert`}
                  onClick={revertDocument}
                  disabled={editorBusy !== null || !editorDirty}
                >
                  还原
                </button>
                <button
                  type="button"
                  className="button button--ghost"
                  data-testid={`${PANEL}-editor-reread`}
                  onClick={() => {
                    void rereadDocument(detail.summary.pack_id);
                  }}
                  disabled={editorBusy !== null}
                >
                  重新读取
                </button>
                <button
                  type="button"
                  className="button button--ghost"
                  data-testid={`${PANEL}-editor-close`}
                  onClick={() => {
                    // 与「换文件」同一套规矩：草稿没保存就不悄悄丢掉。
                    if (editorDirty) {
                      setEditorProblem({
                        title: '还有未保存的修改',
                        detail: '这份草稿还在编辑区里，磁盘上那份没有变。',
                        recovery:
                          '要丢弃改动，先点「还原」把草稿退回磁盘上的那一份，再关闭编辑区；要保留就点「保存」。',
                      });
                      return;
                    }
                    setEditing(null);
                    setEditorProblem(null);
                  }}
                  disabled={editorBusy !== null}
                >
                  关闭编辑区
                </button>
              </div>
              {editorBusy === null ? null : (
                <p className="hint" data-testid={`${PANEL}-editor-busy`} aria-live="polite">
                  正在处理：{editorBusy}……
                </p>
              )}
              {editorProblem === null ? null : (
                <div
                  className="content__editor-problem"
                  role="alert"
                  data-testid={`${PANEL}-editor-problem`}
                >
                  <p>
                    <strong>{editorProblem.title}</strong>
                  </p>
                  <p data-testid={`${PANEL}-editor-problem-detail`}>{editorProblem.detail}</p>
                  <p>{editorProblem.recovery}</p>
                  {editorProblem.stale === true ? (
                    <div className="content__form">
                      <button
                        type="button"
                        className="button"
                        data-testid={`${PANEL}-editor-problem-reread`}
                        onClick={() => {
                          void rereadDocument(detail.summary.pack_id);
                        }}
                        disabled={editorBusy !== null}
                      >
                        重新读取
                      </button>
                    </div>
                  ) : null}
                </div>
              )}
            </section>
          )}

          <h3>操作</h3>
          <div className="content__form">
            <label>
              导出到（一个还不存在的 .wcpack.zip 路径）
              <input
                type="text"
                value={exportDestination}
                data-testid={`${PANEL}-export-destination`}
                placeholder="D:/backups/my-pack_01.wcpack.zip"
                onChange={(event) => {
                  setExportDestination(event.target.value);
                }}
              />
            </label>
            <button
              type="button"
              className="button"
              data-testid={`${PANEL}-export`}
              onClick={() => {
                void exportPack(detail.summary.pack_id);
              }}
              disabled={busy !== null}
            >
              导出
            </button>
          </div>

          {archive === null ? null : (
            <dl className="facts" data-testid={`${PANEL}-archive`}>
              <div className="facts__row">
                <dt>归档路径</dt>
                <dd className="facts__path">
                  <code>{archive.archive_path}</code>
                </dd>
              </div>
              <div className="facts__row">
                <dt>写入</dt>
                <dd>
                  {archive.file_count} 个文件 · {describeBytes(archive.bytes_written)}
                </dd>
              </div>
            </dl>
          )}

          <div className="content__form">
            <label>
              世界档案
              <select
                value={archetype}
                data-testid={`${PANEL}-world-archetype`}
                onChange={(event) => {
                  setArchetype(event.target.value);
                }}
              >
                {ARCHETYPES.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              种子
              <input
                type="text"
                value={seed}
                data-testid={`${PANEL}-world-seed`}
                onChange={(event) => {
                  setSeed(event.target.value);
                }}
              />
            </label>
            <label>
              世界名（可留空，留空用档案的默认名）
              <input
                type="text"
                value={worldName}
                data-testid={`${PANEL}-world-name`}
                onChange={(event) => {
                  setWorldName(event.target.value);
                }}
              />
            </label>
            <label>
              规则集（不选就按包自己的 rules 段）
              <select
                value={rulesetChoice}
                data-testid={`${PANEL}-world-ruleset`}
                onChange={(event) => {
                  setRulesetChoice(event.target.value);
                }}
              >
                <option value="">不选</option>
                {rulesets.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.nameZh}（{item.id}）
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              className="button"
              data-testid={`${PANEL}-build-world`}
              onClick={() => {
                void buildWorld(detail.summary.pack_id);
              }}
              disabled={busy !== null}
            >
              用这个包建世界
            </button>
          </div>

          <div className="content__form">
            {pendingDelete === detail.summary.pack_id ? (
              <>
                <span className="hint" data-testid={`${PANEL}-delete-confirm`}>
                  删除 <code>{detail.summary.pack_id}</code> 不可撤销：目录会被整个移除。
                </span>
                <button
                  type="button"
                  className="button"
                  data-testid={`${PANEL}-delete-confirmed`}
                  onClick={() => {
                    void deletePack(detail.summary.pack_id);
                  }}
                  disabled={busy !== null}
                >
                  确认删除
                </button>
                <button
                  type="button"
                  className="button button--ghost"
                  data-testid={`${PANEL}-delete-cancel`}
                  onClick={() => {
                    setPendingDelete(null);
                  }}
                  disabled={busy !== null}
                >
                  取消
                </button>
              </>
            ) : (
              <button
                type="button"
                className="button button--ghost"
                data-testid={`${PANEL}-delete`}
                onClick={() => {
                  setPendingDelete(detail.summary.pack_id);
                }}
                disabled={busy !== null}
              >
                删除这个包
              </button>
            )}
          </div>
        </section>
      )}

      {shownVerification === null ? null : (
        <section className="panel" data-testid={`${PANEL}-verification`}>
          <h3>校验结果</h3>
          <p className="hint" data-testid={`${PANEL}-verification-verdict`}>
            {shownVerification.matches
              ? '三份摘要一致：这个包可以载入。'
              : '三份摘要对不上：这个包不可载入，载入会让世界读到名不副实的数据。'}
          </p>
          <dl className="facts">
            <div className="facts__row">
              <dt>清单声明</dt>
              <dd className="facts__path">
                <code data-testid={`${PANEL}-verification-declared`}>
                  {shownVerification.declared_content_hash}
                </code>
              </dd>
            </div>
            <div className="facts__row">
              <dt>清单列出</dt>
              <dd className="facts__path">
                <code data-testid={`${PANEL}-verification-listing`}>
                  {shownVerification.listing_content_hash}
                </code>
              </dd>
            </div>
            <div className="facts__row">
              <dt>磁盘实际</dt>
              <dd className="facts__path">
                <code data-testid={`${PANEL}-verification-actual`}>
                  {shownVerification.actual_content_hash}
                </code>
              </dd>
            </div>
            <div className="facts__row">
              <dt>文件数</dt>
              <dd data-testid={`${PANEL}-verification-counts`}>
                清单 {shownVerification.listed_files} · 实际 {shownVerification.actual_files}
              </dd>
            </div>
            <div className="facts__row">
              <dt>总字节</dt>
              <dd>
                声明 {describeBytes(shownVerification.declared_total_bytes)} · 实际{' '}
                {describeBytes(shownVerification.actual_total_bytes)}
              </dd>
            </div>
          </dl>
          {shownVerification.problems.length === 0 ? (
            <p className="hint" data-testid={`${PANEL}-verification-problems-empty`}>
              没有列出具体问题。
            </p>
          ) : (
            <ul data-testid={`${PANEL}-verification-problems`}>
              {shownVerification.problems.map((problem, index) => (
                <li key={`${String(index)}-${problem}`}>{problem}</li>
              ))}
            </ul>
          )}
        </section>
      )}

      <section className="panel" data-testid={`${PANEL}-actions`}>
        <h3>新建与导入</h3>
        <p className="panel__note">
          包名就是目录名，所以这两组按钮都先按同一条规则检查：ASCII 字母、数字、连字符、下划线，
          最长 64 字节。新建与导入都不会覆盖已有的包——同名会被宿主拒绝，请换一个名字。
        </p>

        <div className="content__form">
          <label>
            新包名
            <input
              type="text"
              value={newPackId}
              data-testid={`${PANEL}-new-pack-id`}
              placeholder="my-pack_01"
              onChange={(event) => {
                setNewPackId(event.target.value);
              }}
            />
          </label>
          <button
            type="button"
            className="button"
            data-testid={`${PANEL}-create-blank`}
            onClick={() => {
              void createPack('blank');
            }}
            disabled={busy !== null}
          >
            新建空白包
          </button>
          <button
            type="button"
            className="button"
            data-testid={`${PANEL}-create-builtin`}
            onClick={() => {
              void createPack('builtin');
            }}
            disabled={busy !== null}
          >
            克隆内置包
          </button>
        </div>

        <div className="content__form">
          <label>
            归档路径（.wcpack.zip）
            <input
              type="text"
              value={importSource}
              data-testid={`${PANEL}-import-source`}
              placeholder="D:/exports/other-pack.wcpack.zip"
              onChange={(event) => {
                setImportSource(event.target.value);
              }}
            />
          </label>
          <label>
            包名（可留空，留空用归档文件名）
            <input
              type="text"
              value={importPackId}
              data-testid={`${PANEL}-import-pack-id`}
              placeholder="other-pack"
              onChange={(event) => {
                setImportPackId(event.target.value);
              }}
            />
          </label>
          <button
            type="button"
            className="button"
            data-testid={`${PANEL}-import`}
            onClick={() => {
              void importPack();
            }}
            disabled={busy !== null}
          >
            导入
          </button>
        </div>
      </section>

      {worldReport === null ? null : (
        <section className="panel" data-testid={`${PANEL}-world-report`}>
          <h3>新世界已创建</h3>
          <dl className="facts">
            <div className="facts__row">
              <dt>世界 id</dt>
              <dd className="facts__path">
                <code data-testid={`${PANEL}-world-id`}>{worldReport.world_id}</code>
              </dd>
            </div>
            <div className="facts__row">
              <dt>世界名</dt>
              <dd data-testid={`${PANEL}-world-title`}>{worldReport.name}</dd>
            </div>
            <div className="facts__row">
              <dt>tick / revision</dt>
              <dd data-testid={`${PANEL}-world-cursor`}>
                {worldReport.tick} / {worldReport.revision}
              </dd>
            </div>
            <div className="facts__row">
              <dt>目录</dt>
              <dd className="facts__path">
                <code>{worldReport.directory}</code>
              </dd>
            </div>
            <div className="facts__row">
              <dt>内容包</dt>
              <dd data-testid={`${PANEL}-world-content-pack`}>
                <code>{worldReport.content_pack}</code>（
                {describeOrigin(worldReport.content_origin)}）
              </dd>
            </div>
            <div className="facts__row">
              <dt>状态摘要</dt>
              <dd className="facts__path">
                <code>{worldReport.state_hash}</code>
              </dd>
            </div>
          </dl>
          <p className="hint">
            世界已经落在上面那个目录里。要接着看它，切到「世界」页：那一页挂载时会重新{' '}
            <code>list_worlds</code>，新世界就在列表里。关联标识：
            <code>{worldReport.correlation_id}</code>
          </p>
        </section>
      )}
    </section>
  );
}

/** 路由入口：和媒体页一样，自己渲染 `<main>` 与页头，面板只负责内容。 */
export function ContentPacksPage({ contentClient }: { readonly contentClient: ContentPackClient }) {
  return (
    <main id="studio-main" tabIndex={-1} className="studio__page" data-testid="content-page">
      <header className="studio__header">
        <p className="studio__kicker">内容</p>
        <h1>内容包</h1>
        <p className="studio__subtitle">
          列出、校验、导入导出内容包，并用某个包直接建一个世界。包身份就是目录名，8 条命令分别是{' '}
          <code>list_content_packs</code>、<code>read_content_pack</code>、
          <code>create_content_pack</code>、<code>delete_content_pack</code>、
          <code>import_content_pack</code>、<code>export_content_pack</code>、
          <code>verify_content_pack</code> 与 <code>create_world</code>。
        </p>
      </header>
      <ContentPacksPanel client={contentClient} />
    </main>
  );
}
