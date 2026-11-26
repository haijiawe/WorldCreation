/**
 * Container for the six world layer views.
 *
 * ## One layer at a time, on demand
 *
 * The host accepts a `layer` argument and answers with one read model. The
 * panel therefore fetches **only the layer of the active tab**, and refetches
 * when the tab changes. Two reasons:
 *
 * 1. Cost is lopsided. `politics` alone carries eighteen row vectors; reading
 *    all six on mount would pull that whole answer (and re-pull it on every
 *    reload) to fill a screen that can only show one layer at a time.
 * 2. Freshness is per answer. Each call returns its own `tick` and its own
 *    coverage verdict; caching four tabs while a fifth refreshes would leave
 *    the player comparing numbers folded at two different ticks. Fetching on
 *    demand means everything on screen belongs to the same answer.
 *
 * The tab switch also drops the previous layer instead of showing it while the
 * next one loads: a stale table under a fresh tab label would be the same lie
 * the coverage verdict exists to prevent. Loading, error and re-fetch states go
 * through the shared `PanelStatus` so this panel behaves like the others.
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

/** Chinese tab labels; the wire names stay the identifiers. */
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
  /** The selected world, or null before the world list has a selection. */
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
  // Monotonic guard: a late answer from a previous world/layer/reload must not
  // overwrite the current one (and makes the effect safe to unmount).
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

  // A ready answer belongs to the tab it was fetched for. Between the click that
  // changes the tab and the effect that starts the next fetch, React still holds
  // the previous dto; drawing it under the new tab label would show another
  // layer's rows (and cast the body to the wrong member type). So the answer is
  // only honoured when its own `layer` matches the selected tab, and the panel
  // reads as loading until the matching answer lands.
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
 * The envelope's `layer` is the tag: the body itself is untagged on the wire
 * (`#[serde(untagged)]`), so the cast is what maps the declared layer to the
 * member type the host actually sent.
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
