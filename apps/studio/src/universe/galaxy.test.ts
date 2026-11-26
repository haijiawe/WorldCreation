/**
 * 星系布局的单元测试：坐标是派生的，所以“派生规则”本身要被钉住。
 *
 * 断言的重点不是某个具体坐标值，而是三条不变量：
 *   1. 同一个系统每次派生出同一个坐标（界面可以随时重算）；
 *   2. 连续索引不会重合，半径随索引不减（螺旋而不是一团）；
 *   3. 画不出来的系统进“未定位”，不会堆在原点。
 */
import { describe, expect, it } from 'vitest';

import {
  GALAXY_MAX_SYSTEMS,
  GALAXY_MAX_RADIUS,
  GALAXY_MIN_RADIUS,
  GALAXY_ZOOM_MAX,
  GALAXY_ZOOM_MIN,
  clampZoom,
  layoutGalaxy,
  placeSystem,
  planetAngle,
  planetOrbitRadius,
  spectralModifier,
  starRadius,
  viewTransform,
} from './galaxy';
import type { StarSystemRow } from './types';

function system(index: number, worldSeed = String(1_000 + index)): StarSystemRow {
  return {
    system_index: index,
    world_seed: worldSeed,
    star: {
      name: `恒星${index}`,
      spectral_class: 'G',
      luminosity_milli: 1_000,
      age_gyr_milli: 4_600,
    },
    planets: [],
  };
}

describe('placeSystem', () => {
  it('derives the same point for the same index and seed', () => {
    const first = placeSystem(system(12));
    const second = placeSystem(system(12));

    expect(first).toEqual(second);
    expect(first.kind).toBe('located');
  });

  it('does not give two consecutive indices the same point', () => {
    const a = placeSystem(system(0));
    const b = placeSystem(system(1));

    expect(a.kind).toBe('located');
    expect(b.kind).toBe('located');
    if (a.kind === 'located' && b.kind === 'located') {
      expect(a.point).not.toEqual(b.point);
    }
  });

  it('keeps every derived point inside the view box', () => {
    for (let index = 0; index < 40; index += 1) {
      const placement = placeSystem(system(index));
      expect(placement.kind).toBe('located');
      if (placement.kind === 'located') {
        expect(Math.abs(placement.point.x)).toBeLessThanOrEqual(GALAXY_MAX_RADIUS + 8);
        expect(Math.abs(placement.point.y)).toBeLessThanOrEqual(GALAXY_MAX_RADIUS + 8);
      }
    }
  });

  it('sends an index beyond the layout capacity to the unlocated list', () => {
    const placement = placeSystem(system(GALAXY_MAX_SYSTEMS));

    expect(placement.kind).toBe('unlocated');
    if (placement.kind === 'unlocated') {
      expect(placement.reason).toContain(String(GALAXY_MAX_SYSTEMS));
    }
  });

  it('sends a non-decimal world seed to the unlocated list', () => {
    const placement = placeSystem(system(3, 'not-a-seed'));

    expect(placement.kind).toBe('unlocated');
    if (placement.kind === 'unlocated') {
      expect(placement.reason).toContain('world_seed');
    }
  });

  it('sends a negative index to the unlocated list instead of the origin', () => {
    // 解码器不会放行负数，但布局层自己也要拒绝：宁可说“没位置”，不要画在原点。
    const placement = placeSystem({ ...system(0), system_index: -1 });

    expect(placement.kind).toBe('unlocated');
  });

  it('never derives a point at the exact origin', () => {
    for (let index = 0; index < GALAXY_MAX_SYSTEMS; index += 1) {
      const placement = placeSystem(system(index));
      if (placement.kind === 'located') {
        const radius = Math.hypot(placement.point.x, placement.point.y);
        expect(radius).toBeGreaterThanOrEqual(GALAXY_MIN_RADIUS - 8);
      }
    }
  });
});

describe('layoutGalaxy', () => {
  it('separates located systems from unlocated ones, keeping input order', () => {
    const layout = layoutGalaxy([
      system(0),
      system(1, 'not-a-seed'),
      system(2),
      system(GALAXY_MAX_SYSTEMS),
    ]);

    expect(layout.located.map((item) => item.system.system_index)).toEqual([0, 2]);
    expect(layout.unlocated.map((item) => item.system.system_index)).toEqual([1, GALAXY_MAX_SYSTEMS]);
  });

  it('gives every unlocated system a reason', () => {
    const layout = layoutGalaxy([system(0, 'bad'), system(-3)]);

    expect(layout.unlocated).toHaveLength(2);
    for (const entry of layout.unlocated) {
      expect(entry.reason.length).toBeGreaterThan(0);
    }
  });

  it('returns an empty layout for no systems', () => {
    expect(layoutGalaxy([])).toEqual({ located: [], unlocated: [] });
  });
});

describe('orbit and star helpers', () => {
  it('grows planet orbit radius with the orbit index and then caps it', () => {
    expect(planetOrbitRadius(0)).toBeLessThan(planetOrbitRadius(1));
    expect(planetOrbitRadius(1)).toBeLessThan(planetOrbitRadius(2));
    expect(planetOrbitRadius(500)).toBe(planetOrbitRadius(400));
  });

  it('gives a stable angle per planet id, inside one turn', () => {
    const angle = planetAngle('PLTAAAAAAAAAAAAAAAAAAAAAAA');

    expect(planetAngle('PLTAAAAAAAAAAAAAAAAAAAAAAA')).toBe(angle);
    expect(angle).toBeGreaterThanOrEqual(0);
    expect(angle).toBeLessThan(Math.PI * 2);
  });

  it('draws earlier spectral classes larger and defaults unknown ones', () => {
    expect(starRadius('O')).toBeGreaterThan(starRadius('M'));
    expect(starRadius('?')).toBe(6);
  });

  it('maps spectral classes to a safe css modifier', () => {
    expect(spectralModifier('G')).toBe('g');
    expect(spectralModifier('not-a-class')).toBe('unknown');
  });
});

describe('view helpers', () => {
  it('clamps the zoom to the supported range', () => {
    expect(clampZoom(100)).toBe(GALAXY_ZOOM_MAX);
    expect(clampZoom(0)).toBe(GALAXY_ZOOM_MIN);
    expect(clampZoom(Number.NaN)).toBe(1);
  });

  it('writes one transform string for pan and zoom', () => {
    expect(viewTransform({ zoom: 2, panX: -30, panY: 40 })).toBe(
      'translate(-30 40) scale(2)',
    );
  });
});
