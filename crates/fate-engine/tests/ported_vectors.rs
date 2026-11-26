//! 旧工程 oracle 的移植向量（生成物，勿手改）。
//!
//! # oracle 是怎么来的
//!
//! 旧工程 `D:\NPC` 只有 TS 源码、没有可用的 vitest/esbuild（`node_modules/.bin` 里只有 eslint），
//! 无法直接跑 TS。因此用 `node` 写了一个**只做类型注解剥离**的复刻脚本
//! （`D:\WorldCreation\.tmp\f2-yijing\legacy_ref.mjs`）：
//!
//! * 八卦表、64 卦表**由脚本正则从 `yijingData.ts` 原文解析**（不是手工抄写）；
//! * `mulberry32`（`YijingSystem.ts:213-221`）、`YARROW_BUCKETS`/`yarrowLine`（`:110-121`）、
//!   `tossCoin`/`castHexagramByCoins`（`:133-146`）与 `hexagramToWorldConfig`
//!   （`trigramWorldTable.ts:78-136`）逐行照抄，只删掉了 `number`/`: LineState` 这类注解；
//! * 该脚本复现了旧工程自带测试 `apps/desktop/src/test/worldHexagram.test.ts` 的全部可判定断言
//!   （同种子同卦、八上卦表完整、64 卦细分「乾为天 → science_fiction」、六爻反查等），
//!   因此可以把它当作旧实现的可信 oracle。
//!
//! 下面这些向量就是该脚本对 `(seed 1..=40) × (yarrow, coins)` 的输出，
//! 以及 `mulberry32` 的原始 `u32` 序列（用来证明 32 位截断算术逐位一致）。

use fate_engine::yijing::{CastingMethod, cast_hexagram};

#[derive(Clone, Copy)]
enum Method {
    Yarrow,
    Coins,
}

struct Vector {
    seed: u64,
    method: Method,
    yang: [bool; 6],
    changing: [bool; 6],
    primary_index: u8,
    upper_trigram: u8,
    lower_trigram: u8,
    primary_element: u8,
}

const VECTORS: [Vector; 80] = [
    // seed 1 / yarrow
    Vector {
        seed: 1,
        method: Method::Yarrow,
        yang: [false, true, false, false, false, true],
        changing: [false, true, false, true, true, false],
        primary_index: 4,
        upper_trigram: 4,
        lower_trigram: 2,
        primary_element: 2,
    },
    // seed 1 / coins
    Vector {
        seed: 1,
        method: Method::Coins,
        yang: [false, false, false, true, false, false],
        changing: [false, false, false, false, true, true],
        primary_index: 16,
        upper_trigram: 1,
        lower_trigram: 0,
        primary_element: 0,
    },
    // seed 2 / yarrow
    Vector {
        seed: 2,
        method: Method::Yarrow,
        yang: [false, true, true, false, false, false],
        changing: [false, false, false, false, false, false],
        primary_index: 46,
        upper_trigram: 0,
        lower_trigram: 6,
        primary_element: 2,
    },
    // seed 2 / coins
    Vector {
        seed: 2,
        method: Method::Coins,
        yang: [true, true, true, true, false, true],
        changing: [false, true, false, false, false, false],
        primary_index: 14,
        upper_trigram: 5,
        lower_trigram: 7,
        primary_element: 1,
    },
    // seed 3 / yarrow
    Vector {
        seed: 3,
        method: Method::Yarrow,
        yang: [false, true, true, true, false, true],
        changing: [false, true, false, true, false, false],
        primary_index: 50,
        upper_trigram: 5,
        lower_trigram: 6,
        primary_element: 1,
    },
    // seed 3 / coins
    Vector {
        seed: 3,
        method: Method::Coins,
        yang: [true, true, false, true, false, false],
        changing: [false, false, true, false, false, false],
        primary_index: 54,
        upper_trigram: 1,
        lower_trigram: 3,
        primary_element: 0,
    },
    // seed 4 / yarrow
    Vector {
        seed: 4,
        method: Method::Yarrow,
        yang: [false, true, true, true, true, false],
        changing: [false, false, false, true, false, false],
        primary_index: 28,
        upper_trigram: 3,
        lower_trigram: 6,
        primary_element: 3,
    },
    // seed 4 / coins
    Vector {
        seed: 4,
        method: Method::Coins,
        yang: [true, true, false, false, true, true],
        changing: [false, false, false, false, true, false],
        primary_index: 61,
        upper_trigram: 6,
        lower_trigram: 3,
        primary_element: 0,
    },
    // seed 5 / yarrow
    Vector {
        seed: 5,
        method: Method::Yarrow,
        yang: [false, false, true, false, true, false],
        changing: [false, false, false, false, true, false],
        primary_index: 39,
        upper_trigram: 2,
        lower_trigram: 4,
        primary_element: 4,
    },
    // seed 5 / coins
    Vector {
        seed: 5,
        method: Method::Coins,
        yang: [false, false, false, false, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 20,
        upper_trigram: 6,
        lower_trigram: 0,
        primary_element: 0,
    },
    // seed 6 / yarrow
    Vector {
        seed: 6,
        method: Method::Yarrow,
        yang: [false, true, false, true, false, true],
        changing: [false, true, false, false, false, true],
        primary_index: 64,
        upper_trigram: 5,
        lower_trigram: 2,
        primary_element: 1,
    },
    // seed 6 / coins
    Vector {
        seed: 6,
        method: Method::Coins,
        yang: [false, true, false, true, false, false],
        changing: [false, false, false, false, true, false],
        primary_index: 40,
        upper_trigram: 1,
        lower_trigram: 2,
        primary_element: 0,
    },
    // seed 7 / yarrow
    Vector {
        seed: 7,
        method: Method::Yarrow,
        yang: [true, true, false, false, false, true],
        changing: [true, true, true, false, false, false],
        primary_index: 41,
        upper_trigram: 4,
        lower_trigram: 3,
        primary_element: 2,
    },
    // seed 7 / coins
    Vector {
        seed: 7,
        method: Method::Coins,
        yang: [true, false, true, true, false, true],
        changing: [false, false, false, false, false, false],
        primary_index: 30,
        upper_trigram: 5,
        lower_trigram: 5,
        primary_element: 1,
    },
    // seed 8 / yarrow
    Vector {
        seed: 8,
        method: Method::Yarrow,
        yang: [true, false, true, false, false, true],
        changing: [true, false, false, false, false, false],
        primary_index: 22,
        upper_trigram: 4,
        lower_trigram: 5,
        primary_element: 2,
    },
    // seed 8 / coins
    Vector {
        seed: 8,
        method: Method::Coins,
        yang: [true, false, false, true, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 17,
        upper_trigram: 3,
        lower_trigram: 1,
        primary_element: 3,
    },
    // seed 9 / yarrow
    Vector {
        seed: 9,
        method: Method::Yarrow,
        yang: [true, false, true, false, false, false],
        changing: [false, false, true, false, false, false],
        primary_index: 36,
        upper_trigram: 0,
        lower_trigram: 5,
        primary_element: 2,
    },
    // seed 9 / coins
    Vector {
        seed: 9,
        method: Method::Coins,
        yang: [true, true, true, true, true, false],
        changing: [false, true, false, true, false, false],
        primary_index: 43,
        upper_trigram: 3,
        lower_trigram: 7,
        primary_element: 3,
    },
    // seed 10 / yarrow
    Vector {
        seed: 10,
        method: Method::Yarrow,
        yang: [false, false, false, false, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 20,
        upper_trigram: 6,
        lower_trigram: 0,
        primary_element: 0,
    },
    // seed 10 / coins
    Vector {
        seed: 10,
        method: Method::Coins,
        yang: [true, true, false, false, false, false],
        changing: [true, false, true, false, true, false],
        primary_index: 19,
        upper_trigram: 0,
        lower_trigram: 3,
        primary_element: 2,
    },
    // seed 11 / yarrow
    Vector {
        seed: 11,
        method: Method::Yarrow,
        yang: [false, false, false, false, false, false],
        changing: [false, false, false, false, false, false],
        primary_index: 2,
        upper_trigram: 0,
        lower_trigram: 0,
        primary_element: 2,
    },
    // seed 11 / coins
    Vector {
        seed: 11,
        method: Method::Coins,
        yang: [true, true, false, true, false, false],
        changing: [true, true, false, false, false, true],
        primary_index: 54,
        upper_trigram: 1,
        lower_trigram: 3,
        primary_element: 0,
    },
    // seed 12 / yarrow
    Vector {
        seed: 12,
        method: Method::Yarrow,
        yang: [true, true, false, false, true, true],
        changing: [false, true, false, true, true, true],
        primary_index: 61,
        upper_trigram: 6,
        lower_trigram: 3,
        primary_element: 0,
    },
    // seed 12 / coins
    Vector {
        seed: 12,
        method: Method::Coins,
        yang: [true, true, true, false, false, true],
        changing: [false, false, true, false, false, true],
        primary_index: 26,
        upper_trigram: 4,
        lower_trigram: 7,
        primary_element: 2,
    },
    // seed 13 / yarrow
    Vector {
        seed: 13,
        method: Method::Yarrow,
        yang: [false, true, true, true, true, true],
        changing: [false, false, true, true, true, true],
        primary_index: 44,
        upper_trigram: 7,
        lower_trigram: 6,
        primary_element: 3,
    },
    // seed 13 / coins
    Vector {
        seed: 13,
        method: Method::Coins,
        yang: [true, false, true, true, true, false],
        changing: [false, true, false, true, false, false],
        primary_index: 49,
        upper_trigram: 3,
        lower_trigram: 5,
        primary_element: 3,
    },
    // seed 14 / yarrow
    Vector {
        seed: 14,
        method: Method::Yarrow,
        yang: [true, true, false, true, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 10,
        upper_trigram: 7,
        lower_trigram: 3,
        primary_element: 3,
    },
    // seed 14 / coins
    Vector {
        seed: 14,
        method: Method::Coins,
        yang: [true, false, false, true, true, true],
        changing: [false, true, false, false, false, false],
        primary_index: 25,
        upper_trigram: 7,
        lower_trigram: 1,
        primary_element: 3,
    },
    // seed 15 / yarrow
    Vector {
        seed: 15,
        method: Method::Yarrow,
        yang: [true, true, true, true, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 43,
        upper_trigram: 3,
        lower_trigram: 7,
        primary_element: 3,
    },
    // seed 15 / coins
    Vector {
        seed: 15,
        method: Method::Coins,
        yang: [false, true, true, false, true, true],
        changing: [true, false, false, true, false, false],
        primary_index: 57,
        upper_trigram: 6,
        lower_trigram: 6,
        primary_element: 0,
    },
    // seed 16 / yarrow
    Vector {
        seed: 16,
        method: Method::Yarrow,
        yang: [false, true, false, true, true, true],
        changing: [false, true, false, false, false, true],
        primary_index: 6,
        upper_trigram: 7,
        lower_trigram: 2,
        primary_element: 3,
    },
    // seed 16 / coins
    Vector {
        seed: 16,
        method: Method::Coins,
        yang: [false, false, false, true, true, true],
        changing: [false, true, false, false, false, false],
        primary_index: 12,
        upper_trigram: 7,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 17 / yarrow
    Vector {
        seed: 17,
        method: Method::Yarrow,
        yang: [false, true, false, true, true, false],
        changing: [false, false, false, true, true, false],
        primary_index: 47,
        upper_trigram: 3,
        lower_trigram: 2,
        primary_element: 3,
    },
    // seed 17 / coins
    Vector {
        seed: 17,
        method: Method::Coins,
        yang: [false, true, true, false, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 57,
        upper_trigram: 6,
        lower_trigram: 6,
        primary_element: 0,
    },
    // seed 18 / yarrow
    Vector {
        seed: 18,
        method: Method::Yarrow,
        yang: [true, false, false, true, false, false],
        changing: [false, false, false, false, false, false],
        primary_index: 51,
        upper_trigram: 1,
        lower_trigram: 1,
        primary_element: 0,
    },
    // seed 18 / coins
    Vector {
        seed: 18,
        method: Method::Coins,
        yang: [false, false, true, false, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 39,
        upper_trigram: 2,
        lower_trigram: 4,
        primary_element: 4,
    },
    // seed 19 / yarrow
    Vector {
        seed: 19,
        method: Method::Yarrow,
        yang: [true, true, true, false, false, true],
        changing: [true, false, false, false, true, false],
        primary_index: 26,
        upper_trigram: 4,
        lower_trigram: 7,
        primary_element: 2,
    },
    // seed 19 / coins
    Vector {
        seed: 19,
        method: Method::Coins,
        yang: [false, false, true, true, false, true],
        changing: [true, false, true, false, false, false],
        primary_index: 56,
        upper_trigram: 5,
        lower_trigram: 4,
        primary_element: 1,
    },
    // seed 20 / yarrow
    Vector {
        seed: 20,
        method: Method::Yarrow,
        yang: [false, true, false, true, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 6,
        upper_trigram: 7,
        lower_trigram: 2,
        primary_element: 3,
    },
    // seed 20 / coins
    Vector {
        seed: 20,
        method: Method::Coins,
        yang: [false, false, false, true, true, true],
        changing: [false, true, false, false, false, false],
        primary_index: 12,
        upper_trigram: 7,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 21 / yarrow
    Vector {
        seed: 21,
        method: Method::Yarrow,
        yang: [true, true, true, true, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 43,
        upper_trigram: 3,
        lower_trigram: 7,
        primary_element: 3,
    },
    // seed 21 / coins
    Vector {
        seed: 21,
        method: Method::Coins,
        yang: [false, true, true, true, true, false],
        changing: [true, false, false, false, false, false],
        primary_index: 28,
        upper_trigram: 3,
        lower_trigram: 6,
        primary_element: 3,
    },
    // seed 22 / yarrow
    Vector {
        seed: 22,
        method: Method::Yarrow,
        yang: [false, true, true, true, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 28,
        upper_trigram: 3,
        lower_trigram: 6,
        primary_element: 3,
    },
    // seed 22 / coins
    Vector {
        seed: 22,
        method: Method::Coins,
        yang: [true, true, false, false, false, false],
        changing: [false, false, false, true, true, false],
        primary_index: 19,
        upper_trigram: 0,
        lower_trigram: 3,
        primary_element: 2,
    },
    // seed 23 / yarrow
    Vector {
        seed: 23,
        method: Method::Yarrow,
        yang: [true, true, false, true, true, true],
        changing: [true, true, false, false, false, false],
        primary_index: 10,
        upper_trigram: 7,
        lower_trigram: 3,
        primary_element: 3,
    },
    // seed 23 / coins
    Vector {
        seed: 23,
        method: Method::Coins,
        yang: [true, false, true, true, false, true],
        changing: [false, true, true, false, false, false],
        primary_index: 30,
        upper_trigram: 5,
        lower_trigram: 5,
        primary_element: 1,
    },
    // seed 24 / yarrow
    Vector {
        seed: 24,
        method: Method::Yarrow,
        yang: [true, false, true, true, false, true],
        changing: [false, true, false, true, false, true],
        primary_index: 30,
        upper_trigram: 5,
        lower_trigram: 5,
        primary_element: 1,
    },
    // seed 24 / coins
    Vector {
        seed: 24,
        method: Method::Coins,
        yang: [true, true, true, false, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 5,
        upper_trigram: 2,
        lower_trigram: 7,
        primary_element: 4,
    },
    // seed 25 / yarrow
    Vector {
        seed: 25,
        method: Method::Yarrow,
        yang: [false, false, false, false, true, true],
        changing: [false, false, false, false, false, true],
        primary_index: 20,
        upper_trigram: 6,
        lower_trigram: 0,
        primary_element: 0,
    },
    // seed 25 / coins
    Vector {
        seed: 25,
        method: Method::Coins,
        yang: [true, true, false, false, false, false],
        changing: [true, false, true, true, false, true],
        primary_index: 19,
        upper_trigram: 0,
        lower_trigram: 3,
        primary_element: 2,
    },
    // seed 26 / yarrow
    Vector {
        seed: 26,
        method: Method::Yarrow,
        yang: [false, false, false, true, false, false],
        changing: [false, false, false, true, false, false],
        primary_index: 16,
        upper_trigram: 1,
        lower_trigram: 0,
        primary_element: 0,
    },
    // seed 26 / coins
    Vector {
        seed: 26,
        method: Method::Coins,
        yang: [true, false, true, true, true, false],
        changing: [true, false, true, false, true, false],
        primary_index: 49,
        upper_trigram: 3,
        lower_trigram: 5,
        primary_element: 3,
    },
    // seed 27 / yarrow
    Vector {
        seed: 27,
        method: Method::Yarrow,
        yang: [true, true, true, true, false, true],
        changing: [false, true, true, true, false, false],
        primary_index: 14,
        upper_trigram: 5,
        lower_trigram: 7,
        primary_element: 1,
    },
    // seed 27 / coins
    Vector {
        seed: 27,
        method: Method::Coins,
        yang: [false, true, false, false, false, true],
        changing: [true, false, true, false, true, false],
        primary_index: 4,
        upper_trigram: 4,
        lower_trigram: 2,
        primary_element: 2,
    },
    // seed 28 / yarrow
    Vector {
        seed: 28,
        method: Method::Yarrow,
        yang: [true, false, false, false, true, true],
        changing: [false, false, false, false, false, false],
        primary_index: 42,
        upper_trigram: 6,
        lower_trigram: 1,
        primary_element: 0,
    },
    // seed 28 / coins
    Vector {
        seed: 28,
        method: Method::Coins,
        yang: [false, true, true, false, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 48,
        upper_trigram: 2,
        lower_trigram: 6,
        primary_element: 4,
    },
    // seed 29 / yarrow
    Vector {
        seed: 29,
        method: Method::Yarrow,
        yang: [true, true, true, true, true, true],
        changing: [false, true, false, false, false, false],
        primary_index: 1,
        upper_trigram: 7,
        lower_trigram: 7,
        primary_element: 3,
    },
    // seed 29 / coins
    Vector {
        seed: 29,
        method: Method::Coins,
        yang: [false, false, false, true, true, true],
        changing: [true, true, true, false, true, false],
        primary_index: 12,
        upper_trigram: 7,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 30 / yarrow
    Vector {
        seed: 30,
        method: Method::Yarrow,
        yang: [false, false, true, true, true, true],
        changing: [false, false, false, true, true, false],
        primary_index: 33,
        upper_trigram: 7,
        lower_trigram: 4,
        primary_element: 3,
    },
    // seed 30 / coins
    Vector {
        seed: 30,
        method: Method::Coins,
        yang: [false, false, false, true, true, false],
        changing: [false, true, false, false, true, false],
        primary_index: 45,
        upper_trigram: 3,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 31 / yarrow
    Vector {
        seed: 31,
        method: Method::Yarrow,
        yang: [false, false, false, true, true, true],
        changing: [false, false, false, true, false, false],
        primary_index: 12,
        upper_trigram: 7,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 31 / coins
    Vector {
        seed: 31,
        method: Method::Coins,
        yang: [true, false, false, false, false, false],
        changing: [true, true, false, false, false, false],
        primary_index: 24,
        upper_trigram: 0,
        lower_trigram: 1,
        primary_element: 2,
    },
    // seed 32 / yarrow
    Vector {
        seed: 32,
        method: Method::Yarrow,
        yang: [true, false, true, false, false, true],
        changing: [false, false, false, false, false, false],
        primary_index: 22,
        upper_trigram: 4,
        lower_trigram: 5,
        primary_element: 2,
    },
    // seed 32 / coins
    Vector {
        seed: 32,
        method: Method::Coins,
        yang: [true, false, false, true, false, false],
        changing: [false, false, false, false, false, true],
        primary_index: 51,
        upper_trigram: 1,
        lower_trigram: 1,
        primary_element: 0,
    },
    // seed 33 / yarrow
    Vector {
        seed: 33,
        method: Method::Yarrow,
        yang: [false, false, false, true, true, false],
        changing: [false, false, false, true, false, false],
        primary_index: 45,
        upper_trigram: 3,
        lower_trigram: 0,
        primary_element: 3,
    },
    // seed 33 / coins
    Vector {
        seed: 33,
        method: Method::Coins,
        yang: [true, true, false, false, false, false],
        changing: [true, false, false, false, false, false],
        primary_index: 19,
        upper_trigram: 0,
        lower_trigram: 3,
        primary_element: 2,
    },
    // seed 34 / yarrow
    Vector {
        seed: 34,
        method: Method::Yarrow,
        yang: [false, false, true, true, true, false],
        changing: [false, false, true, false, true, false],
        primary_index: 31,
        upper_trigram: 3,
        lower_trigram: 4,
        primary_element: 3,
    },
    // seed 34 / coins
    Vector {
        seed: 34,
        method: Method::Coins,
        yang: [false, true, true, true, false, false],
        changing: [false, false, false, false, true, false],
        primary_index: 32,
        upper_trigram: 1,
        lower_trigram: 6,
        primary_element: 0,
    },
    // seed 35 / yarrow
    Vector {
        seed: 35,
        method: Method::Yarrow,
        yang: [true, false, false, false, true, true],
        changing: [true, false, false, false, false, false],
        primary_index: 42,
        upper_trigram: 6,
        lower_trigram: 1,
        primary_element: 0,
    },
    // seed 35 / coins
    Vector {
        seed: 35,
        method: Method::Coins,
        yang: [false, true, false, false, false, true],
        changing: [false, false, false, false, false, false],
        primary_index: 4,
        upper_trigram: 4,
        lower_trigram: 2,
        primary_element: 2,
    },
    // seed 36 / yarrow
    Vector {
        seed: 36,
        method: Method::Yarrow,
        yang: [false, false, true, true, false, false],
        changing: [true, true, false, true, false, false],
        primary_index: 62,
        upper_trigram: 1,
        lower_trigram: 4,
        primary_element: 0,
    },
    // seed 36 / coins
    Vector {
        seed: 36,
        method: Method::Coins,
        yang: [false, false, true, true, true, true],
        changing: [false, false, true, false, false, true],
        primary_index: 33,
        upper_trigram: 7,
        lower_trigram: 4,
        primary_element: 3,
    },
    // seed 37 / yarrow
    Vector {
        seed: 37,
        method: Method::Yarrow,
        yang: [false, false, true, false, true, false],
        changing: [false, true, true, false, false, false],
        primary_index: 39,
        upper_trigram: 2,
        lower_trigram: 4,
        primary_element: 4,
    },
    // seed 37 / coins
    Vector {
        seed: 37,
        method: Method::Coins,
        yang: [false, false, false, false, false, false],
        changing: [false, false, false, false, false, false],
        primary_index: 2,
        upper_trigram: 0,
        lower_trigram: 0,
        primary_element: 2,
    },
    // seed 38 / yarrow
    Vector {
        seed: 38,
        method: Method::Yarrow,
        yang: [false, false, true, false, false, true],
        changing: [false, false, true, false, false, false],
        primary_index: 52,
        upper_trigram: 4,
        lower_trigram: 4,
        primary_element: 2,
    },
    // seed 38 / coins
    Vector {
        seed: 38,
        method: Method::Coins,
        yang: [false, false, true, true, true, false],
        changing: [false, false, false, false, false, false],
        primary_index: 31,
        upper_trigram: 3,
        lower_trigram: 4,
        primary_element: 3,
    },
    // seed 39 / yarrow
    Vector {
        seed: 39,
        method: Method::Yarrow,
        yang: [true, false, false, true, false, false],
        changing: [true, false, false, true, false, false],
        primary_index: 51,
        upper_trigram: 1,
        lower_trigram: 1,
        primary_element: 0,
    },
    // seed 39 / coins
    Vector {
        seed: 39,
        method: Method::Coins,
        yang: [false, false, true, true, false, false],
        changing: [false, false, false, true, false, false],
        primary_index: 62,
        upper_trigram: 1,
        lower_trigram: 4,
        primary_element: 0,
    },
    // seed 40 / yarrow
    Vector {
        seed: 40,
        method: Method::Yarrow,
        yang: [false, false, true, false, true, false],
        changing: [false, false, true, false, false, false],
        primary_index: 39,
        upper_trigram: 2,
        lower_trigram: 4,
        primary_element: 4,
    },
    // seed 40 / coins
    Vector {
        seed: 40,
        method: Method::Coins,
        yang: [false, false, true, true, false, true],
        changing: [false, false, false, false, true, false],
        primary_index: 56,
        upper_trigram: 5,
        lower_trigram: 4,
        primary_element: 1,
    },
];

/// `mulberry32` 的原始 `u32` 输出（每个种子取前 8 个），来自旧 TS 的同一实现。
const MULBERRY_RAW: [(u64, [u32; 8]); 8] = [
    (
        0,
        [
            1144304738, 1416247, 958946056, 627933444, 2007157716, 2340967985, 2642484575,
            2787370982,
        ],
    ),
    (
        1,
        [
            2693262067, 11749833, 2265367787, 4213581821, 4159151403, 1207330352, 2632122864,
            3095568220,
        ],
    ),
    (
        7,
        [
            50271532, 266108690, 4195786334, 3002305430, 2239590375, 1741702388, 2002453909,
            1030470827,
        ],
    ),
    (
        12345,
        [
            4207900869, 1317490944, 2079646450, 3513001552, 2187978186, 1492380277, 316786230,
            3291647763,
        ],
    ),
    (
        24680,
        [
            1872899737, 3221563555, 1861439151, 704025587, 1047255591, 2102403790, 1326574494,
            3605892481,
        ],
    ),
    (
        5201314,
        [
            2112459340, 3794693880, 3900909902, 796501570, 1737008276, 3615412463, 3430336591,
            227739876,
        ],
    ),
    (
        2147483648,
        [
            3524353788, 1924613307, 3365584844, 2199219949, 3602660773, 1806097541, 3841765038,
            4005884542,
        ],
    ),
    (
        4294967295,
        [
            3850105811, 813802916, 3073704848, 4054706436, 3630262831, 2315588663, 2922715533,
            2042566601,
        ],
    ),
];

#[test]
fn ported_vectors_match_legacy_oracle() {
    for vector in &VECTORS {
        let method = match vector.method {
            Method::Yarrow => CastingMethod::Yarrow,
            Method::Coins => CastingMethod::Coins,
        };
        let reading = cast_hexagram(vector.seed, method);
        assert_eq!(
            reading.lines.map(|line| line.yang),
            vector.yang,
            "seed {} 的六爻阴阳与旧 oracle 不一致",
            vector.seed
        );
        assert_eq!(
            reading.lines.map(|line| line.changing),
            vector.changing,
            "seed {} 的变爻与旧 oracle 不一致",
            vector.seed
        );
        assert_eq!(
            reading.primary_index, vector.primary_index,
            "seed {}",
            vector.seed
        );
        assert_eq!(
            reading.upper_trigram, vector.upper_trigram,
            "seed {}",
            vector.seed
        );
        assert_eq!(
            reading.lower_trigram, vector.lower_trigram,
            "seed {}",
            vector.seed
        );
        assert_eq!(
            reading.primary_element, vector.primary_element,
            "seed {}",
            vector.seed
        );
    }
}

#[test]
fn mulberry32_matches_legacy_bit_for_bit() {
    use fate_engine::yijing::Mulberry32;

    for (seed, expected) in MULBERRY_RAW {
        let mut rng = Mulberry32::new(seed);
        let actual = std::array::from_fn::<u32, 8, _>(|_| rng.next_u32());
        assert_eq!(
            actual, expected,
            "seed {seed} 的 mulberry32 原始输出与旧 TS 不一致"
        );
    }
}

#[test]
fn mulberry32_truncates_seed_to_32_bits_like_javascript() {
    use fate_engine::yijing::Mulberry32;

    // 旧实现 `let a = seed >>> 0`：只用低 32 位。高位不同的种子必须给出同一序列。
    let mut low = Mulberry32::new(0x0000_0000_1234_5678);
    let mut high = Mulberry32::new(0xFFFF_0000_1234_5678);
    for _ in 0..16 {
        assert_eq!(low.next_u32(), high.next_u32());
    }
}
