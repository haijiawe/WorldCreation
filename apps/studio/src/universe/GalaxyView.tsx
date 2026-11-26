/**
 * 星系视图：把一页系统画成可缩放、可平移的星图（纯 SVG，不引入任何图形库）。
 *
 * 为什么坐标是“派生”的：`universe/types.ts` 的 `StarSystemRow` 只有
 * `system_index` 与 `world_seed`，整条 DTO 链（含 Rust 侧 `crates/world-gen`）
 * 都没有位置字段。视图因此不假装知道星图；它把索引铺成黄金角螺旋、用种子加一点
 * 抖动，得到一份**仅用于展示**的布局（见 `galaxy.ts`）。界面上必须写明这一点，
 * 否则读者会把像素位置当成世界事实。画不出来的系统进“未定位”列表，带原因，
 * 不堆在原点。
 *
 * 交互：
 *   - 拖拽平移、方向键平移、`+`/`-` 缩放、`0` 复位，按钮提供同样能力；
 *   - 每个系统是一个可聚焦的 `role="button"`，Enter/Space 选中，Esc 取消；
 *   - 选中后右侧栏显示名称、行星数与行星摘要（名称、轨道、kind、lod、温度、生命）。
 *
 * 行星仍然用轨道环画：环半径随 `orbit_index` 外扩，圆点角度由 `planet_id` 派生，
 * 环的线型按 `lod` 区分（实线 full / 虚线 reduced / 点线 aggregate），
 * 颜色按 `kind`，有生命的单独标字——不靠颜色单独承载信息。
 */
import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from 'react';

import {
  GALAXY_HALF_EXTENT,
  GALAXY_INITIAL_VIEW,
  GALAXY_PAN_STEP,
  GALAXY_VIEW_BOX,
  GALAXY_ZOOM_STEP,
  clampZoom,
  layoutGalaxy,
  planetAngle,
  planetOrbitRadius,
  spectralModifier,
  starRadius,
  viewTransform,
  type GalaxyView as GalaxyViewState,
} from './galaxy';
import type { PlanetRow, StarSystemRow } from './types';

/** `Fixed` 是 Q20 定点：一个整数单位是 2^20 raw（§4.3.1）。 */
const FIXED_SCALE = 1_048_576;

export interface GalaxyViewProps {
  /** 已加载的全部系统（翻页后是追加后的数组）。 */
  readonly systems: readonly StarSystemRow[];
}

export function GalaxyView({ systems }: GalaxyViewProps) {
  const layout = useMemo(() => layoutGalaxy(systems), [systems]);
  const [selected, setSelected] = useState<number | null>(null);
  const [view, setView] = useState<GalaxyViewState>(GALAXY_INITIAL_VIEW);

  const svgRef = useRef<SVGSVGElement | null>(null);
  const dragRef = useRef<{ pointerId: number; lastX: number; lastY: number } | null>(null);

  const selectedSystem =
    selected === null
      ? null
      : (systems.find((system) => system.system_index === selected) ?? null);
  const selectedPoint =
    selected === null
      ? null
      : (layout.located.find((entry) => entry.system.system_index === selected)?.point ?? null);

  const zoomBy = useCallback((factor: number) => {
    setView((current) => ({ ...current, zoom: clampZoom(current.zoom * factor) }));
  }, []);

  const resetView = useCallback(() => {
    setView(GALAXY_INITIAL_VIEW);
  }, []);

  /**
   * 屏幕像素换算成 SVG 用户单位。
   *
   * jsdom 没有布局，`getBoundingClientRect().width` 是 0；此时退回 1:1，
   * 既不会产生 NaN，也不会让拖拽在测试里变成“没反应”。真实浏览器里按视口宽度
   * 换算，拖拽的手感与缩放无关（先除 zoom 再乘单位）。
   */
  const unitsPerPixel = useCallback((): number => {
    const width = svgRef.current?.getBoundingClientRect().width ?? 0;
    if (!Number.isFinite(width) || width <= 0) {
      return 1;
    }
    return (GALAXY_HALF_EXTENT * 2) / width;
  }, []);

  const handleViewportKeyDown = (event: ReactKeyboardEvent<SVGSVGElement>) => {
    switch (event.key) {
      case 'ArrowLeft':
        setView((current) => ({ ...current, panX: round2(current.panX - GALAXY_PAN_STEP) }));
        break;
      case 'ArrowRight':
        setView((current) => ({ ...current, panX: round2(current.panX + GALAXY_PAN_STEP) }));
        break;
      case 'ArrowUp':
        setView((current) => ({ ...current, panY: round2(current.panY - GALAXY_PAN_STEP) }));
        break;
      case 'ArrowDown':
        setView((current) => ({ ...current, panY: round2(current.panY + GALAXY_PAN_STEP) }));
        break;
      case '+':
      case '=':
        zoomBy(GALAXY_ZOOM_STEP);
        break;
      case '-':
      case '_':
        zoomBy(1 / GALAXY_ZOOM_STEP);
        break;
      case '0':
        resetView();
        break;
      case 'Escape':
        // Esc 是“取消选中”，不是“复位视图”：两者不该共用一个键。
        if (selected !== null) {
          setSelected(null);
        } else {
          return;
        }
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const handlePointerDown = (event: ReactPointerEvent<SVGSVGElement>) => {
    dragRef.current = { pointerId: event.pointerId, lastX: event.clientX, lastY: event.clientY };
    // jsdom 没有 pointer capture 实现，浏览器里没有它拖出视口就会断。
    const target = event.currentTarget;
    if (typeof target.setPointerCapture === 'function') {
      try {
        target.setPointerCapture(event.pointerId);
      } catch {
        // 捕获失败不影响拖拽本身：只是离开视口后会丢事件。
      }
    }
  };

  const handlePointerMove = (event: ReactPointerEvent<SVGSVGElement>) => {
    const drag = dragRef.current;
    if (drag === null) {
      return;
    }
    const dx = event.clientX - drag.lastX;
    const dy = event.clientY - drag.lastY;
    drag.lastX = event.clientX;
    drag.lastY = event.clientY;
    if (dx === 0 && dy === 0) {
      return;
    }
    const scale = unitsPerPixel();
    setView((current) => ({
      ...current,
      panX: round2(current.panX + (dx * scale) / current.zoom),
      panY: round2(current.panY + (dy * scale) / current.zoom),
    }));
  };

  const endDrag = (event: ReactPointerEvent<SVGSVGElement>) => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (drag === null) {
      return;
    }
    const target = event.currentTarget;
    if (typeof target.releasePointerCapture === 'function') {
      try {
        target.releasePointerCapture(drag.pointerId);
      } catch {
        // 已经释放过就忽略。
      }
    }
  };

  return (
    <section className="galaxy" data-testid="universe-systems" aria-label="星系视图">
      <p className="panel__note" data-testid="galaxy-layout-note">
        布局是<strong>派生</strong>的：宿主的星图 DTO 没有坐标字段，节点位置由{' '}
        <code>system_index</code> 与 <code>world_seed</code> 确定性算出，只用于展示，
        <strong>不是世界坐标</strong>；算不出位置的系统会进下面的“未定位”列表，不会堆在原点。
      </p>

      <div className="galaxy__toolbar" data-testid="galaxy-toolbar">
        <span className="galaxy__zoom" data-testid="galaxy-zoom-level">
          ×{view.zoom.toFixed(2)}
        </span>
        <button
          type="button"
          className="button button--small"
          data-testid="galaxy-zoom-in"
          onClick={() => {
            zoomBy(GALAXY_ZOOM_STEP);
          }}
        >
          放大
        </button>
        <button
          type="button"
          className="button button--small"
          data-testid="galaxy-zoom-out"
          onClick={() => {
            zoomBy(1 / GALAXY_ZOOM_STEP);
          }}
        >
          缩小
        </button>
        <button
          type="button"
          className="button button--small"
          data-testid="galaxy-reset"
          onClick={resetView}
        >
          复位视图
        </button>
        <span className="hint">
          拖拽或方向键平移 · <code>+</code>/<code>-</code> 缩放 · <code>0</code> 复位 · 系统上按
          Enter 选中，Esc 取消
        </span>
      </div>

      <svg
        ref={svgRef}
        className="galaxy__svg"
        data-testid="galaxy-viewport"
        viewBox={GALAXY_VIEW_BOX}
        role="group"
        aria-label="星系视图：方向键平移，加减号缩放，Tab 聚焦系统后用 Enter 选中"
        tabIndex={0}
        onKeyDown={handleViewportKeyDown}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
      >
        <g data-testid="galaxy-transform" transform={viewTransform(view)}>
          {layout.located.map((entry) => (
            <SystemNode
              key={entry.system.system_index}
              system={entry.system}
              x={entry.point.x}
              y={entry.point.y}
              selected={selected === entry.system.system_index}
              onSelect={setSelected}
            />
          ))}
        </g>
      </svg>

      {selectedSystem === null ? (
        <p className="hint" data-testid="galaxy-selection-hint">
          还没有选中系统：点一个星点，或 Tab 到系统后按 Enter，右侧会出现它的行星摘要。
        </p>
      ) : (
        <SystemSidebar
          system={selectedSystem}
          point={selectedPoint}
          onClose={() => {
            setSelected(null);
          }}
        />
      )}

      {layout.unlocated.length === 0 ? null : (
        <section className="galaxy__unlocated" data-testid="galaxy-unlocated">
          <h3>未定位（{layout.unlocated.length}）</h3>
          <p className="panel__note">
            这些系统在本页数据里找不到可派生的位置，所以没有被画进星图：它们仍然存在，
            只是这张派生布局不替它们编坐标。
          </p>
          <ul className="galaxy__unlocated-list">
            {layout.unlocated.map((entry) => (
              <li key={entry.system.system_index} data-testid={`unlocated-${entry.system.system_index}`}>
                系统 #{entry.system.system_index} · {entry.system.star.name} · 行星{' '}
                {entry.system.planets.length} 颗 —— {entry.reason}
              </li>
            ))}
          </ul>
        </section>
      )}
    </section>
  );
}

interface SystemNodeProps {
  readonly system: StarSystemRow;
  readonly x: number;
  readonly y: number;
  readonly selected: boolean;
  readonly onSelect: (index: number) => void;
}

function SystemNode({ system, x, y, selected, onSelect }: SystemNodeProps) {
  const index = system.system_index;
  const modifier = spectralModifier(system.star.spectral_class);
  const classes = [
    'galaxy__system',
    `galaxy__system--${modifier}`,
    selected ? 'galaxy__system--selected' : '',
  ]
    .filter((name) => name !== '')
    .join(' ');

  const handleKeyDown = (event: ReactKeyboardEvent<SVGGElement>) => {
    if (event.key === 'Enter' || event.key === ' ' || event.key === 'Spacebar') {
      // 空格默认会滚动页面，选中前先拦掉。
      event.preventDefault();
      event.stopPropagation();
      onSelect(index);
    }
  };

  return (
    <g
      className={classes}
      data-testid={`system-row-${index}`}
      data-selected={selected ? 'true' : 'false'}
      transform={`translate(${x} ${y})`}
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      aria-label={`选择系统 #${index}（${system.star.name}）`}
      onClick={() => {
        onSelect(index);
      }}
      onKeyDown={handleKeyDown}
    >
      <circle className="galaxy__halo" r={starRadius(system.star.spectral_class) * 1.8} />
      <circle className="galaxy__star" r={starRadius(system.star.spectral_class)} />
      <text className="galaxy__label" data-testid={`system-star-${index}`} y={-13} textAnchor="middle">
        {system.star.name}
      </text>
      <text
        className="galaxy__spectral"
        data-testid={`system-spectral-${index}`}
        y={20}
        textAnchor="middle"
      >
        {system.star.spectral_class} 型
      </text>
      <text
        className="galaxy__seed"
        data-testid={`system-world-seed-${index}`}
        y={30}
        textAnchor="middle"
      >
        种子 {system.world_seed}
      </text>
      <g data-testid={`system-planets-${index}`}>
        {system.planets.map((planet) => (
          <PlanetNode key={planet.planet_id} planet={planet} />
        ))}
      </g>
    </g>
  );
}

function PlanetNode({ planet }: { readonly planet: PlanetRow }) {
  const orbitRadius = planetOrbitRadius(planet.orbit_index);
  const angle = planetAngle(planet.planet_id);
  const x = round2(Math.cos(angle) * orbitRadius);
  const y = round2(Math.sin(angle) * orbitRadius);
  const classes = [
    'planet-chip',
    `planet-chip--${planet.kind}`,
    `planet-chip--lod-${planet.lod}`,
    planet.has_life ? 'planet-chip--life' : '',
    'galaxy__planet-node',
  ]
    .filter((name) => name !== '')
    .join(' ');
  const celsius = formatFixedCelsius(planet.mean_temperature_milli_c);

  return (
    <g
      className={classes}
      data-testid={`planet-${planet.planet_id}`}
      data-kind={planet.kind}
      data-lod={planet.lod}
      data-has-life={planet.has_life ? 'true' : 'false'}
      // `mean_temperature_milli_c` 在 DOM 里始终是 Q20 原始整数；下面的 °C 只是显示派生。
      data-raw-temperature-milli-c={planet.mean_temperature_milli_c}
    >
      <title>{`${planet.name} · ${planet.kind} · ${planet.lod} · ${celsius}`}</title>
      <circle className="galaxy__orbit" r={orbitRadius} />
      <circle className="galaxy__planet" cx={x} cy={y} r={3.2} />
      <text className="galaxy__planet-temp" x={x} y={round2(y - 5)} textAnchor="middle">
        {celsius}
      </text>
      {planet.has_life ? (
        <text
          className="galaxy__planet-life"
          data-testid={`planet-life-${planet.planet_id}`}
          x={x}
          y={round2(y + 11)}
          textAnchor="middle"
        >
          有生命
        </text>
      ) : null}
    </g>
  );
}

interface SystemSidebarProps {
  readonly system: StarSystemRow;
  readonly point: { readonly x: number; readonly y: number } | null;
  readonly onClose: () => void;
}

function SystemSidebar({ system, point, onClose }: SystemSidebarProps) {
  return (
    <aside className="galaxy__sidebar" data-testid="galaxy-sidebar" aria-label="系统详情">
      <div className="galaxy__sidebar-head">
        <h3 data-testid="galaxy-sidebar-title">{system.star.name}</h3>
        <button
          type="button"
          className="button button--small"
          data-testid="galaxy-sidebar-close"
          onClick={onClose}
        >
          关闭
        </button>
      </div>
      <p className="galaxy__sidebar-meta">
        系统 #{system.system_index} · {system.star.spectral_class} 型 · 行星{' '}
        <span data-testid="galaxy-sidebar-planets-count">{system.planets.length}</span> 颗 · 世界种子{' '}
        <span className="facts__u64">{system.world_seed}</span>
      </p>
      <p className="galaxy__sidebar-meta">
        派生位置{' '}
        <span data-testid="galaxy-sidebar-point">
          {point === null ? '未定位' : `(${point.x}, ${point.y})`}
        </span>{' '}
        · 展示用，不是世界坐标
      </p>

      {system.planets.length === 0 ? (
        <p className="hint" data-testid="galaxy-sidebar-empty">
          这个系统在本页没有行星记录：不是“没有行星”，而是这一页的投影里没有。
        </p>
      ) : (
        <ul className="galaxy__sidebar-planets" data-testid="galaxy-sidebar-planets">
          {system.planets.map((planet) => (
            <li key={planet.planet_id} data-testid={`galaxy-sidebar-planet-${planet.planet_id}`}>
              <span className="galaxy__sidebar-planet-name">{planet.name}</span> · 轨道 #
              {planet.orbit_index} · <code>{planet.kind}</code> / <code>{planet.lod}</code> ·{' '}
              {formatFixedCelsius(planet.mean_temperature_milli_c)}
              {planet.has_life ? ' · 有生命' : ''}
            </li>
          ))}
        </ul>
      )}
    </aside>
  );
}

/** 保留两位小数：坐标只是画图用，两位足够，也便于断言。 */
function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

/**
 * 把 `Fixed` Q20 原始温度渲染成 °C，仅供显示。
 *
 * 线上值永远是精确整数（§4.3.1 禁止送浮点），所以除法放到最后一刻，
 * 原始整数同时保留在 `data-raw-temperature-milli-c` 上。
 */
function formatFixedCelsius(rawMilliC: number): string {
  return `${(rawMilliC / FIXED_SCALE).toFixed(2)} °C`;
}
