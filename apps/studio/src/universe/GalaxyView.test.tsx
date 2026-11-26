/**
 * 星系视图（`GalaxyView`）的行为，JOB-0025。
 *
 * 这里断言的是“读者能不能正确理解这张图”，而不是像素：
 *
 *   1. 节点位置是**派生**的，界面必须自己说出来（宿主的 DTO 没有坐标字段）；
 *   2. 点选或键盘选中后出现侧栏，写着系统名、行星数、行星摘要；Esc 与关闭按钮
 *      都能取消；
 *   3. 画不出位置的系统进“未定位”列表，而不是堆在原点被当成真实位置；
 *   4. 缩放/平移真的改了 `<g transform>`，复位真的回到初值。
 *
 * 断言用 `getAttribute('class')` 而不是 `element.className`：行星与系统现在是
 * SVG 节点，SVG 元素上的 `className` 是 `SVGAnimatedString`，不是字符串。
 */
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { GalaxyView } from './GalaxyView';
import type { PlanetRow, StarSystemRow } from './types';

/** 3.50 °C 的 Q20 原始整数（§4.3.1：线缆上永远是整数）。 */
const TEMP_3_50 = 3_670_016;

function planet(overrides: Partial<PlanetRow> = {}): PlanetRow {
  return {
    planet_id: 'PLNT0000000000000000000001',
    name: '海岸',
    orbit_index: 0,
    lod: 'full',
    kind: 'rocky',
    mean_temperature_milli_c: TEMP_3_50,
    mass_earth_milli: 1_000,
    has_life: false,
    ...overrides,
  };
}

function system(overrides: Partial<StarSystemRow> = {}): StarSystemRow {
  return {
    system_index: 0,
    world_seed: '1000',
    star: {
      name: '恒星0',
      spectral_class: 'G',
      luminosity_milli: 1_000,
      age_gyr_milli: 4_600,
    },
    planets: [planet()],
    ...overrides,
  };
}

describe('GalaxyView / 派生布局与节点', () => {
  it('为每个可定位系统画一个可聚焦节点，并写明布局是派生的', () => {
    render(<GalaxyView systems={[system({ system_index: 0 }), system({ system_index: 1 })]} />);

    for (const index of [0, 1]) {
      const node = screen.getByTestId(`system-row-${index}`);
      expect(node.getAttribute('role')).toBe('button');
      // 键盘可聚焦：tabIndex 写在属性上，读 attribute 而不是 React 的 prop。
      expect(node.getAttribute('tabindex')).toBe('0');
      // 位置来自派生布局，所以一定带一个 translate(...)。
      expect(node.getAttribute('transform')).toMatch(/^translate\(/);
    }

    const note = screen.getByTestId('galaxy-layout-note').textContent ?? '';
    expect(note).toContain('派生');
    expect(note).toContain('不是世界坐标');
  });

  it('把行星画成轨道环加圆点，并带上 kind 与 lod', () => {
    render(
      <GalaxyView
        systems={[
          system({
            planets: [
              planet({
                planet_id: 'PLNTGAS000000000000000001',
                name: '气态一号',
                orbit_index: 1,
                kind: 'gas_giant',
                lod: 'aggregate',
              }),
            ],
          }),
        ]}
      />,
    );

    const node = screen.getByTestId('planet-PLNTGAS000000000000000001');
    // 轨道环：一个不填充的圆，半径跟着 orbit_index 走。
    expect(node.querySelector('circle.galaxy__orbit')).not.toBeNull();
    expect(node.querySelector('circle.galaxy__planet')).not.toBeNull();
    expect(node.getAttribute('class')).toContain('planet-chip--gas_giant');
    expect(node.getAttribute('class')).toContain('planet-chip--lod-aggregate');
    expect(node.getAttribute('data-kind')).toBe('gas_giant');
    expect(node.getAttribute('data-lod')).toBe('aggregate');
    // 原始温度留在 data-* 上，°C 只是显示派生。
    expect(node.getAttribute('data-raw-temperature-milli-c')).toBe(String(TEMP_3_50));
    expect(node.textContent).toContain('3.50 °C');
  });
});

describe('GalaxyView / 选中与侧栏', () => {
  it('点击系统后侧栏给出行星数量与行星摘要，关闭按钮能收起', () => {
    render(
      <GalaxyView
        systems={[
          system({
            planets: [
              planet({ planet_id: 'PLNTROCKY000000000000001', name: '海岸', orbit_index: 0 }),
              planet({
                planet_id: 'PLNTLIFE0000000000000002',
                name: '沃野',
                orbit_index: 2,
                kind: 'ocean',
                has_life: true,
              }),
            ],
          }),
        ]}
      />,
    );

    // 没选中时只有提示，没有侧栏。
    expect(screen.getByTestId('galaxy-selection-hint')).toBeTruthy();
    expect(screen.queryByTestId('galaxy-sidebar')).toBeNull();

    fireEvent.click(screen.getByTestId('system-row-0'));

    const sidebar = screen.getByTestId('galaxy-sidebar');
    expect(sidebar.textContent).toContain('恒星0');
    expect(screen.getByTestId('galaxy-sidebar-planets-count').textContent).toBe('2');
    // 行星摘要逐条列出：名字、轨道、kind/lod、温度、有没有生命。
    expect(screen.getByTestId('galaxy-sidebar-planet-PLNTLIFE0000000000000002').textContent).toContain(
      '沃野',
    );
    expect(sidebar.textContent).toContain('3.50 °C');
    expect(sidebar.textContent).toContain('有生命');
    // 派生坐标要标明“展示用”，不能被当成世界坐标。
    expect(screen.getByTestId('galaxy-sidebar-point').textContent).toMatch(/\(|未定位/);
    expect(sidebar.textContent).toContain('不是世界坐标');
    // 选中状态对辅助技术可见。
    expect(screen.getByTestId('system-row-0').getAttribute('aria-pressed')).toBe('true');
    expect(screen.queryByTestId('galaxy-selection-hint')).toBeNull();

    fireEvent.click(screen.getByTestId('galaxy-sidebar-close'));
    expect(screen.queryByTestId('galaxy-sidebar')).toBeNull();
    expect(screen.getByTestId('galaxy-selection-hint')).toBeTruthy();
  });

  it('用 Enter 选中、用 Esc 取消，不依赖鼠标', () => {
    render(<GalaxyView systems={[system({ system_index: 0 })]} />);

    const node = screen.getByTestId('system-row-0');
    fireEvent.keyDown(node, { key: 'Enter' });
    expect(screen.getByTestId('galaxy-sidebar')).toBeTruthy();
    expect(node.getAttribute('aria-pressed')).toBe('true');

    // Esc 由视口处理，从节点冒泡上去。
    fireEvent.keyDown(node, { key: 'Escape' });
    expect(screen.queryByTestId('galaxy-sidebar')).toBeNull();
    expect(screen.getByTestId('system-row-0').getAttribute('aria-pressed')).toBe('false');
  });
});

describe('GalaxyView / 未定位系统', () => {
  it('把算不出位置的系统放进列表，并且不把它画在原点', () => {
    render(
      <GalaxyView
        systems={[
          system({ system_index: 0, world_seed: '1000' }),
          // 种子不是十进制文本：坐标无法派生。
          system({ system_index: 1, world_seed: 'not-a-seed' }),
        ]}
      />,
    );

    const unlocated = screen.getByTestId('galaxy-unlocated');
    expect(unlocated.textContent).toContain('系统 #1');
    expect(unlocated.textContent).toContain('world_seed');

    // 它没有被画进星图——堆在原点会被读者当成真实位置。
    expect(screen.queryByTestId('system-row-1')).toBeNull();
    expect(screen.getByTestId('system-row-0')).toBeTruthy();
    expect(screen.getByTestId('unlocated-1')).toBeTruthy();
  });
});

describe('GalaxyView / 缩放与平移', () => {
  it('按钮改缩放，方向键改平移，复位回到初值', () => {
    render(<GalaxyView systems={[system()]} />);

    const transform = () => screen.getByTestId('galaxy-transform').getAttribute('transform');
    expect(transform()).toBe('translate(0 0) scale(1)');
    expect(screen.getByTestId('galaxy-zoom-level').textContent).toBe('×1.00');

    fireEvent.click(screen.getByTestId('galaxy-zoom-in'));
    expect(screen.getByTestId('galaxy-zoom-level').textContent).toBe('×1.25');
    expect(transform()).toBe('translate(0 0) scale(1.25)');

    fireEvent.click(screen.getByTestId('galaxy-zoom-out'));
    expect(screen.getByTestId('galaxy-zoom-level').textContent).toBe('×1.00');

    // 视口接方向键：平移一个固定步长。
    fireEvent.keyDown(screen.getByTestId('galaxy-viewport'), { key: 'ArrowRight' });
    expect(transform()).toBe('translate(40 0) scale(1)');

    fireEvent.click(screen.getByTestId('galaxy-reset'));
    expect(transform()).toBe('translate(0 0) scale(1)');
    expect(screen.getByTestId('galaxy-zoom-level').textContent).toBe('×1.00');
  });

  it('缩放有上下限，连点也不会越界', () => {
    render(<GalaxyView systems={[system()]} />);

    const zoomLevel = () => screen.getByTestId('galaxy-zoom-level').textContent;
    for (let click = 0; click < 20; click += 1) {
      fireEvent.click(screen.getByTestId('galaxy-zoom-in'));
    }
    expect(zoomLevel()).toBe('×4.00');

    for (let click = 0; click < 40; click += 1) {
      fireEvent.click(screen.getByTestId('galaxy-zoom-out'));
    }
    expect(zoomLevel()).toBe('×0.40');
  });
});
