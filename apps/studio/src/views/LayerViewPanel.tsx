/**
 * 六个世界图层视图的容器。
 *
 * ## 一次一层，按需读取
 *
 * host 接受 `layer` 参数，并只回一份读模型。因此
 * 面板**只抓取活动标签页的那一层**，并在标签切换时重新抓取。
 * 原因有两条：
 *
 * 1. 代价并不对称。仅 `politics` 一项就带着十八个行向量；
 *    在挂载时读全部六层，会把整个答案拉下来（而且每次重载都要再拉一次），
 *    只为填满一个同一时刻只能显示一层的屏幕。
 * 2. 新鲜度是按答案计的。每次调用返回自己的 `tick` 和自己的覆盖裁定；
 *    缓存四个标签页而第五个在刷新，会让玩家比较
 *    在两个不同 tick 下折算出的数字。按需抓取
 *    意味着屏幕上的一切都属于同一个答案。
 *
 * 标签切换还会丢弃上一层，而不是在下一层加载时继续显示它：
 * 在新鲜标签下摆一张过期表格，正是覆盖裁定存在的意义所要防止的那种谎言。
 * Loading、error 与 re-fetch 状态都走共享的 `PanelStatus`，
 * 所以这个面板的行为与其他面板一致。
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type {
  CultureView,
  ExplorationView,
  IndustryView,
  LayerView,
  MilitaryView,
  PoliticsView,
  StageView,
  WorldLayerViewDto,
} from '@worldcreation/contracts';

import { PanelStatus } from '../pages/panelStates';
import type { ProjectionFailure } from '../projection/errors';
import { LAYER_NAMES, type LayerName, type LayerViewClient } from './client';
import { CoverageLine } from './coverage';
import { CultureLayer } from './CultureLayer';
import { explainLayerViewError } from './errors';
import { ExplorationLayer } from './ExplorationLayer';
import { IndustryLayer } from './IndustryLayer';
import { MilitaryLayer } from './MilitaryLayer';
import { PoliticsLayer } from './PoliticsLayer';
import { IdChip } from './rows';
import { StageLayer } from './StageLayer';

/** 中文标签页标签；线上名保持为标识符。 */
const LAYER_LABELS: Readonly<Record<LayerName, string>> = {
  politics: '政治',
  military: '军事',
  exploration: '探索',
  stage: '舞台',
  industry: '产业',
  culture: '文化',
};

type LayerViewState =
  | { readonly status: 'loading' }
  | { readonly status: 'ready'; readonly dto: WorldLayerViewDto }
  | { readonly status: 'error'; readonly failure: ProjectionFailure }
  | { readonly status: 'backpressure'; readonly failure: ProjectionFailure };

function failureState(failure: ProjectionFailure): LayerViewState {
  return failure.kind === 'backpressure'
    ? { status: 'backpressure', failure }
    : { status: 'error', failure };
}

export interface LayerViewPanelProps {
  readonly client: LayerViewClient;
  /** * 选中的世界；在世界列表做出选择之前为 null。 */
  readonly worldId: string | null;
  /**
   * 空层时“去看诊断页”的去处。
   *
   * 面板不自己跳转：路由属于世界页，一个只读投影面板不该知道别的页面在哪。
   * 缺省时不画那个按钮，调用方（WorldPage）照旧可以不传。
   */
  readonly onOpenDiagnostics?: () => void;
}

export function LayerViewPanel({ client, worldId, onOpenDiagnostics }: LayerViewPanelProps) {
  const [layer, setLayer] = useState<LayerName>('politics');
  const [nonce, setNonce] = useState(0);
  const [state, setState] = useState<LayerViewState>({ status: 'loading' });
  // 单调守卫：来自先前世界/layer/重载的迟到答复不得
  // 覆盖当前的（这也让该 effect 可以安全卸载）。
  const tokenRef = useRef(0);

  useEffect(() => {
    if (worldId === null) {
      return undefined;
    }
    const token = (tokenRef.current += 1);
    setState({ status: 'loading' });
    const request = { worldId, layer };
    void (async () => {
      try {
        const dto = await client.layerView(request);
        if (tokenRef.current !== token) {
          return;
        }
        setState({ status: 'ready', dto });
      } catch (error) {
        if (tokenRef.current !== token) {
          return;
        }
        setState(failureState(explainLayerViewError(error)));
      }
    })();
    return () => {
      tokenRef.current += 1;
    };
  }, [client, worldId, layer, nonce]);

  const reload = useCallback(() => {
    setNonce((value) => value + 1);
  }, []);

  const select = useCallback((next: LayerName) => {
    setLayer(next);
  }, []);

  // 就绪的答复属于它被取取的那个标签页。在点击
  // 切换标签页与启动下一次取取的 effect 之间，React 仍持有
  // 先前的 dto；在新标签页标签下绘制它会显示另一个
  // 层的行（并会把 body 强制转换成错误的成员类型）。因此答复
  // 只有在其自身的 `layer` 与选中标签页匹配时才被采信，
  // 而面板在匹配的答复落地前读作加载中。
  const answer =
    state.status === 'ready' && state.dto.layer === layer ? state.dto : null;
  const statusState: LayerViewState =
    state.status === 'ready' && state.dto.layer !== layer ? { status: 'loading' } : state;

  return (
    <section className="panel" data-testid="panel-layer-view">
      <h2>世界分层视图</h2>
      <p className="panel__note">
        command <code>world_layer_view</code> · 一次只读一个分层（当前 tab 的那层），
        因为光 politics 一层就有十八条行向量，六层全读会把最重的回答重复拉六遍；
        而且每个回答带自己的 tick 与覆盖判定，按需取能保证屏幕上的数字都出自同一次读取。
      </p>
      {worldId === null ? (
        <p className="hint" data-testid="layer-view-no-world">
          还没有选中世界：先在世界列表里选一个世界，再看它的分层数字。没有世界时不发请求
          （host 会把空的 world_id 当成参数错误拒掉）。
        </p>
      ) : (
        <>
          <div className="layer-tabs" role="tablist" aria-label="世界分层" data-testid="layer-tabs">
            {LAYER_NAMES.map((name) => {
              const active = name === layer;
              return (
                <button
                  key={name}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  className={
                    active ? 'layer-tabs__tab layer-tabs__tab--active' : 'layer-tabs__tab'
                  }
                  data-testid={`layer-tab-${name}`}
                  onClick={() => select(name)}
                >
                  {LAYER_LABELS[name]}
                </button>
              );
            })}
          </div>
          <PanelStatus
            panel="layer-view"
            state={statusState}
            loadingText="正在读取这一层的数字…"
            emptyText="这一层没有可显示的内容。"
            onReload={reload}
          />
          {answer === null ? null : (
            <>
              <CoverageLine coverage={answer.coverage} />
              <p className="hint" data-testid="layer-view-tick">
                layer <code>{answer.layer}</code> · tick{' '}
                <span className="facts__u64">{answer.tick}</span> · 世界{' '}
                <IdChip value={answer.world_id} />
              </p>
              <LayerBody
                layer={layer}
                view={answer.view}
                onOpenDiagnostics={onOpenDiagnostics}
              />
            </>
          )}
          <p className="panel__footer">
            <button
              type="button"
              className="button"
              data-testid="layer-view-reload"
              onClick={reload}
              disabled={state.status === 'loading'}
            >
              重新读取这一层
            </button>
          </p>
        </>
      )}
    </section>
  );
}

interface LayerBodyProps {
  readonly layer: LayerName;
  readonly view: LayerView;
  readonly onOpenDiagnostics?: () => void;
}

/**
 * 信封里的 `layer` 是标签：body 本身在 wire 上是不带标签的
 * （`#[serde(untagged)]`），所以这次的 cast 就是把声明的 layer 映射到
 * host 实际发送的成员类型。
 */
function LayerBody({ layer, view, onOpenDiagnostics }: LayerBodyProps) {
  switch (layer) {
    case 'politics':
      return <PoliticsLayer view={view as PoliticsView} onOpenDiagnostics={onOpenDiagnostics} />;
    case 'military':
      return <MilitaryLayer view={view as MilitaryView} onOpenDiagnostics={onOpenDiagnostics} />;
    case 'exploration':
      return (
        <ExplorationLayer view={view as ExplorationView} onOpenDiagnostics={onOpenDiagnostics} />
      );
    case 'stage':
      return <StageLayer view={view as StageView} onOpenDiagnostics={onOpenDiagnostics} />;
    case 'industry':
      return <IndustryLayer view={view as IndustryView} onOpenDiagnostics={onOpenDiagnostics} />;
    case 'culture':
      return <CultureLayer view={view as CultureView} onOpenDiagnostics={onOpenDiagnostics} />;
  }
}
