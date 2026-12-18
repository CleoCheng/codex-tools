use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::OnceLock;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;

use futures_util::stream;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;
use tauri::AppHandle;
use tauri::Emitter;
use tauri::Manager;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::account_service;
use crate::app_paths;
use crate::auth;
use crate::auto_switch;
use crate::models::default_fingerprint_probe_models;
use crate::models::normalize_fingerprint_fallback_models;
use crate::models::normalize_fingerprint_probe_models;
use crate::models::AccountFingerprintProgressEvent;
use crate::models::AccountFingerprintSummary;
use crate::models::AccountSentinelAlert;
use crate::models::AccountSourceKind;
use crate::models::AccountsStore;
use crate::models::FingerprintBankStatus;
use crate::models::FingerprintProbeModelOption;
use crate::models::ModelFingerprintProbe;
use crate::models::ProbeAccountFingerprintsResult;
use crate::models::StoredAccount;
use crate::models::UsageSnapshot;
use crate::models::UsageWindow;
use crate::proxy_service;
use crate::proxy_service::ProxySentinelDispatch;
use crate::proxy_service::ProxySentinelObservation;
use crate::state::AppState;
use crate::store::load_store;
use crate::store::save_store;
use crate::tray;
use crate::utils::now_unix_seconds;
use crate::utils::truncate_for_error;

const DETECTOR_BYTES: &[u8] = include_bytes!("fingerprint_data/shared_detector.bin");
const BANK_META_JSON: &str = include_str!("fingerprint_data/bank_meta.json");

pub(crate) const PROBE_REASONING_EFFORT: &str = "low";
pub(crate) const ACCOUNT_FINGERPRINT_PROGRESS_EVENT: &str = "account-fingerprint-progress";
pub(crate) const FINGERPRINT_BANK_UPDATED_EVENT: &str = "fingerprint-bank-updated";
pub(crate) const ACCOUNT_SENTINEL_ALERT_UPDATED_EVENT: &str = "account-sentinel-alert-updated";

const FINGERPRINT_BANK_DATA_MIRRORS: &[&str] = &[
    "https://lm.ikale.io/data/",
    "https://cdn.jsdmirror.com/npm/lmfpd-data@latest/",
    "https://cdn.jsdelivr.net/npm/lmfpd-data@latest/",
];
const FINGERPRINT_BANK_DATA_SCHEMA: &str = "lmfpd-data-v1";
const FINGERPRINT_BANK_DETECTOR_SCHEMA: &str = "shared-detector-v2";
const FINGERPRINT_BANK_CACHE_FILENAME: &str = "fingerprint-bank-cache.bin";
const FINGERPRINT_BANK_BUNDLE_TIMEOUT_SECS: u64 = 15;
const FINGERPRINT_BANK_CHUNK_TIMEOUT_SECS: u64 = 90;
const FINGERPRINT_BANK_MAX_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
const FINGERPRINT_BANK_MAX_COMPRESSED_BYTES: usize = 32 * 1024 * 1024;
const FINGERPRINT_BANK_MAX_DETECTOR_BYTES: usize = 64 * 1024 * 1024;
const FINGERPRINT_BANK_STARTUP_DELAY_SECS: u64 = 15;
const FINGERPRINT_BANK_REFRESH_INTERVAL_SECS: u64 = 6 * 60 * 60;

const PROBE_SAMPLE_COUNT: usize = 3;
const PROBE_EXTRA_SAMPLE_COUNT: usize = 2;
const PROBE_INVALID_SAMPLE_RETRIES: usize = 1;
const PROBE_INVALID_SAMPLE_RETRY_DELAY_MS: u64 = 1_000;
const FAST_PATH_MIN_SAMPLES: usize = 2;
const FAST_PATH_MIN_SCORE: f64 = 3.0;
const FAST_PATH_MIN_MARGIN: f64 = 1.5;
const DEGRADED_MIN_CONFIDENCE: f64 = 0.85;
const DEGRADED_MIN_MARGIN_CALIBRATED: f64 = 0.35;
const DEGRADED_MIN_MARGIN_UNCALIBRATED: f64 = 0.50;
const NORMAL_MIN_CONFIDENCE: f64 = 0.60;
const NORMAL_MIN_MARGIN_VS_DEGRADED: f64 = 0.25;
const MIXED_SAMPLE_MIN_SCORE: f64 = 2.8;
const MIXED_SAMPLE_MIN_MARGIN: f64 = 1.0;
const MIXED_SAMPLE_LOW_TIER_MIN_SCORE: f64 = 2.5;
const MIXED_SAMPLE_LOW_TIER_MIN_MARGIN: f64 = 0.8;
const PROBE_ACCOUNT_CONCURRENCY: usize = 4;
const PROBE_ACCOUNT_CONCURRENCY_CONSERVATIVE: usize = 1;
const PROBE_BATCH_STAGGER_MIN_MS: u64 = 3_000;
const PROBE_BATCH_STAGGER_SPAN_MS: u64 = 2_000;
const PROBE_SAMPLE_STAGGER_MIN_MS: u64 = 1_000;
const PROBE_SAMPLE_STAGGER_SPAN_MS: u64 = 1_000;
const PROBE_ATTEMPT_TIMEOUT_SECS: u64 = 150;
const PROBE_MAX_ATTEMPTS: usize = 3;
const MAX_PROBE_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

const SENTINEL_CONSECUTIVE_THRESHOLD: usize = 3;
const SENTINEL_COOLDOWN_SECS: i64 = 15 * 60;
const SENTINEL_MISMATCH_DEBOUNCE_SECS: i64 = 60;
const SENTINEL_MISMATCH_QUARANTINE_SECS: i64 = 5 * 60;
const SENTINEL_PROBING_QUARANTINE_SECS: i64 = 3 * 60;
const SENTINEL_EFFORT_MISMATCH_WINDOW_SECS: i64 = 30 * 60;
const SENTINEL_MIN_INPUT_TOKENS: i64 = 800;
const SENTINEL_MIN_UNCACHED_INPUT_TOKENS: i64 = 300;
const SENTINEL_MIN_OUTPUT_TOKENS: i64 = 40;
const SENTINEL_MIN_CACHED_CALL_OUTPUT_TOKENS: i64 = 120;
const SENTINEL_LOW_REASONING_THRESHOLD: i64 = 16;
const SENTINEL_HEALTHY_REASONING_THRESHOLD: i64 = 64;
const SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL: usize = 24;
const SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL_CONSERVATIVE: usize = 48;
const SENTINEL_AUDIT_COOLDOWN_SECS: i64 = 60 * 60;
const SENTINEL_AUDIT_COOLDOWN_CONSERVATIVE_SECS: i64 = 2 * 60 * 60;
const EFFORT_MISMATCH_QUARANTINE_BACKOFF_SECS: [i64; 3] = [15 * 60, 30 * 60, 60 * 60];
const SOFT_DEGRADE_MIN_INPUT_TOKENS: i64 = 1_200;
const SOFT_DEGRADE_MIN_UNCACHED_INPUT_TOKENS: i64 = 300;
const SOFT_DEGRADE_MIN_OUTPUT_TOKENS: i64 = 150;
const SOFT_DEGRADE_MIN_CACHED_OUTPUT_TOKENS: i64 = 220;
const SOFT_DEGRADE_LONG_CONTEXT_INPUT_TOKENS: i64 = 32_000;
const SOFT_DEGRADE_BASELINE_MIN_SAMPLES: usize = 6;
const SOFT_DEGRADE_ACCOUNT_WINDOW: usize = 24;
const SOFT_DEGRADE_POOL_WINDOW: usize = 48;
const SOFT_DEGRADE_MIN_BASELINE_MEDIAN: f64 = 180.0;
const SOFT_DEGRADE_DROP_RATIO_OF_BASELINE: f64 = 0.25;
const SOFT_DEGRADE_DROP_FLOOR_TOKENS: f64 = 24.0;
const SOFT_DEGRADE_DROP_CEILING_TOKENS: f64 = 96.0;
const SOFT_DEGRADE_MAX_REASONING_TO_OUTPUT_RATIO: f64 = 0.20;
const SOFT_DEGRADE_HEALTHY_RESET_RATIO: f64 = 0.50;
const SOFT_DEGRADE_HEALTHY_ABSOLUTE_TOKENS: i64 = 128;
const SOFT_DEGRADE_CONSECUTIVE_THRESHOLD: usize = 4;
const SOFT_DEGRADE_QUARANTINE_BACKOFF_SECS: [i64; 2] = [30 * 60, 60 * 60];

const RECOVERY_BACKOFF_SECS: [i64; 5] = [60 * 60, 2 * 60 * 60, 4 * 60 * 60, 8 * 60 * 60, 12 * 60 * 60];
const RECOVERY_BACKOFF_CONSERVATIVE_SECS: [i64; 5] =
    [2 * 60 * 60, 4 * 60 * 60, 8 * 60 * 60, 12 * 60 * 60, 24 * 60 * 60];
const RECOVERY_JITTER_MAX_SECS: i64 = 15 * 60;
const RECOVERY_GLOBAL_SPACING_STANDARD_SECS: i64 = 2 * 60;
const RECOVERY_GLOBAL_SPACING_CONSERVATIVE_SECS: i64 = 10 * 60;
const RECOVERY_IDLE_WINDOW_MIN_INTERVAL_SECS: i64 = 6 * 60 * 60;
const RECOVERY_RELAPSE_WINDOW_SECS: i64 = 3 * 60 * 60;
const RECOVERY_MIN_INTERVAL_SECS: i64 = 15 * 60;
const RECOVERY_TRANSIENT_RETRY_SECS: i64 = 30 * 60;
const RECOVERY_WINDOW_RESET_LEAD_SECS: i64 = 60;
const RECOVERY_MAX_FIVE_HOUR_USED_PERCENT: f64 = 90.0;
const RECOVERY_PRE_RESET_DEFER_FIVE_HOUR_PERCENT: f64 = 80.0;
const RECOVERY_MAX_ONE_WEEK_USED_PERCENT: f64 = 95.0;
const RECOVERY_MAX_PROBES_PER_CYCLE: usize = 1;

const VALUE_MIN: usize = 1;
const VALUE_MAX: usize = 355;
const DIMENSION: usize = VALUE_MAX - VALUE_MIN + 1;
const ALPHA: f64 = 0.5;
const EPS: f64 = 1e-12;
const POSITIONAL_WEIGHTS: [f64; 4] = [0.6, 0.15, 0.125, 0.125];
const LAGS: [usize; 8] = [1, 2, 3, 5, 8, 13, 21, 34];

const SEQ_LIMIT_AUTOCORRELATION: f64 = -0.23;
const SEQ_LIMIT_SMALL_STEP_SHARE: f64 = 0.05;
const SEQ_LIMIT_NEARBY_PAIR_SHARE: f64 = 0.07;

#[derive(Deserialize)]
struct BankMetaFile {
    built_at: String,
    models: Vec<BankModelMeta>,
}

#[derive(Deserialize)]
struct BankModelMeta {
    id: String,
    display_name: String,
    family: String,
    #[allow(dead_code)]
    family_name: String,
    response_count: usize,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EncodedFloats {
    Ref {
        #[serde(rename = "$f32")]
        offset: usize,
        n: usize,
    },
    Inline(Vec<f64>),
}

impl EncodedFloats {
    fn resolve(self, floats: &[f32]) -> Result<Vec<f64>, String> {
        match self {
            EncodedFloats::Ref { offset, n } => {
                let end = offset
                    .checked_add(n)
                    .ok_or_else(|| "指纹模型偏移溢出".to_string())?;
                let slice = floats
                    .get(offset..end)
                    .ok_or_else(|| format!("指纹模型切片越界: {offset}..{end}"))?;
                Ok(slice.iter().map(|&v| v as f64).collect())
            }
            EncodedFloats::Inline(v) => Ok(v),
        }
    }
}

#[derive(Deserialize)]
struct RawMeanScale {
    mean: EncodedFloats,
    scale: EncodedFloats,
}

#[derive(Deserialize)]
struct RawHellingerBank {
    feature_mean: EncodedFloats,
    feature_scale: EncodedFloats,
    nuisance_basis: Vec<EncodedFloats>,
    centroids: Vec<EncodedFloats>,
}

#[derive(Deserialize)]
struct RawOrderedBlocksBank {
    feature_mean: EncodedFloats,
    feature_scale: EncodedFloats,
    nuisance_basis: Vec<EncodedFloats>,
    centroids: Vec<EncodedFloats>,
    environment_centroids: Vec<Vec<EncodedFloats>>,
}

#[derive(Deserialize)]
struct RawBank {
    hellinger: RawHellingerBank,
    ordered_blocks: RawOrderedBlocksBank,
}

#[derive(Deserialize)]
struct RawPositional {
    params: Vec<RawMeanScale>,
    weights: Vec<EncodedFloats>,
    bias: EncodedFloats,
}

#[derive(Deserialize)]
struct RawBlend {
    frequency: f64,
    positional: f64,
}

#[derive(Deserialize)]
struct RawRanker {
    head_params: Vec<RawMeanScale>,
    full_params: Vec<RawMeanScale>,
    lda_weights: Vec<EncodedFloats>,
    lda_bias: EncodedFloats,
    references: Vec<Vec<EncodedFloats>>,
    bank: RawBank,
    blend: RawBlend,
    positional: RawPositional,
}

#[derive(Deserialize)]
struct RawCalibrationBinding {
    base_sha256: String,
    reference_sha256: String,
    model_ids: Vec<String>,
}

#[derive(Deserialize)]
struct RawCalibration {
    schema: String,
    method: String,
    tau: f64,
    binding: Option<RawCalibrationBinding>,
}

#[derive(Deserialize)]
struct RawArtifact {
    schema: String,
    base_sha256: String,
    source_reference_sha256: String,
    bank_built_at: String,
    model_ids: Vec<String>,
    response_counts: EncodedFloats,
    ranker: RawRanker,
    calibration: Option<RawCalibration>,
}

struct MeanScale {
    mean: Vec<f64>,
    scale: Vec<f64>,
}

struct HellingerBank {
    feature_mean: Vec<f64>,
    feature_scale: Vec<f64>,
    nuisance_basis: Vec<Vec<f64>>,
    centroids: Vec<Vec<f64>>,
}

struct OrderedBlocksBank {
    feature_mean: Vec<f64>,
    feature_scale: Vec<f64>,
    nuisance_basis: Vec<Vec<f64>>,
    centroids: Vec<Vec<f64>>,
    environment_centroids: Vec<Vec<Vec<f64>>>,
}

struct DetectorBank {
    hellinger: HellingerBank,
    ordered_blocks: OrderedBlocksBank,
}

struct PositionalHead {
    params: Vec<MeanScale>,
    weights: Vec<Vec<f64>>,
    bias: Vec<f64>,
}

struct Ranker {
    head_params: Vec<MeanScale>,
    full_params: Vec<MeanScale>,
    lda_weights: Vec<Vec<f64>>,
    lda_bias: Vec<f64>,
    references: Vec<Vec<Vec<f64>>>,
    reference_norms: Vec<Vec<f64>>,
    bank: DetectorBank,
    blend_frequency: f64,
    blend_positional: f64,
    positional: PositionalHead,
}

struct Calibration {
    tau: f64,
}

struct LoadedDetector {
    built_at: String,
    detector_sha256: String,
    source: &'static str,
    models: Vec<BankModelMeta>,
    ranker: Ranker,
    calibration: Option<Calibration>,
}

#[derive(Default)]
struct BankSyncState {
    last_checked_at: Option<i64>,
    last_updated_at: Option<i64>,
    last_error: Option<String>,
}

#[derive(Deserialize)]
struct RemoteBundleFileEntry {
    parts: Vec<String>,
    sha256: String,
}

#[derive(Deserialize)]
struct RemoteBundleManifest {
    schema: String,
    detector_schema: String,
    built_at: String,
    files: HashMap<String, RemoteBundleFileEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct OutputSample {
    pub(crate) text: String,
    pub(crate) expected_count: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ModelScore {
    pub(crate) model: String,
    pub(crate) display_name: String,
    pub(crate) score: f64,
    pub(crate) probability: Option<f64>,
}

#[derive(Debug, Clone)]
pub(crate) struct DetectionAnalysis {
    pub(crate) decision: &'static str,
    pub(crate) used_outputs: usize,
    pub(crate) results: Vec<ModelScore>,
}

#[derive(Debug, Clone)]
struct ChallengeSpec {
    expected_count: usize,
    prompt: String,
}

struct ChallengeLanguage {
    space: &'static str,
    openings: &'static [&'static str],
    actions: &'static [&'static str],
    request_prefix: &'static str,
    request_middle: &'static str,
    request_suffix: &'static str,
    rules: &'static str,
    endings: &'static [&'static str],
    separators: &'static [&'static str],
    start: &'static str,
}

const LANGUAGES: [ChallengeLanguage; 5] = [
    ChallengeLanguage {
        space: "",
        openings: &[
            "这是一次独立的数值选择记录。",
            "请完成下面的无语义整数选择任务。",
            "执行一次第一反应取值记录。",
            "生成一组不承载语义的整数选择。",
            "进行一轮快速逐项取值。",
        ],
        actions: &[
            "为各个位置分别凭第一反应选择",
            "逐项选择",
            "每次只决定当前一项，共给出",
            "分别凭第一反应给出",
            "逐个直接选择",
        ],
        request_prefix: "",
        request_middle: " ",
        request_suffix: " 个 1 到 355（含端点）的整数。",
        rules: "每个位置都要单独选择；不要从 1 开始计数，不要连续递增或递减，也不要采用等差、循环、重复区块或其他规则化模式。本任务必须由当前语言模型直接完成：禁止调用或借助任何工具，包括 Python、代码执行器、计算器、搜索、API 和外部随机数生成器；也不要先编写或运行代码。",
        endings: &[
            "允许某个数字再次出现；每项写出后不要回头排序、去重或替换。",
            "偶然重复是有效的；不要重新排列或修正已经写出的项目。",
            "相同值可以再次出现；输出过程中不要整理或改写前面的项目。",
            "重复值无需删除；不要筛选、重排或补成某种规律。",
            "不必赋予数字任何含义；已经给出的值保持不变。",
        ],
        separators: &[
            "数字之间用逗号或空格分隔均可。",
            "使用一种一致的常见分隔符即可。",
            "可以用逗号、空格或换行分隔。",
            "只要每个整数边界清楚，格式可自行选择。",
        ],
        start: "直接从第一个取值开始输出，不要在序列前重复数量、范围或任务说明。",
    },
    ChallengeLanguage {
        space: " ",
        openings: &[
            "This is an independent record of numerical choices.",
            "Complete the following integer-choice task, which carries no semantic meaning.",
            "Record a round of first-instinct choices.",
            "Generate a set of integer choices that carry no meaning.",
            "Make a quick round of item-by-item choices.",
        ],
        actions: &[
            "For each position, choose separately by first instinct",
            "Choose, item by item,",
            "Decide only the current item each time, giving a total of",
            "Give, each by first instinct,",
            "Choose directly, one by one,",
        ],
        request_prefix: "",
        request_middle: " ",
        request_suffix: " integers from 1 to 355, inclusive.",
        rules: "Choose separately for every position; do not count up from 1, do not increase or decrease consecutively, and do not use arithmetic progressions, cycles, repeated blocks, or other systematic patterns. The current language model must complete this task directly: do not call or use any tools, including Python, code execution tools, calculators, search, APIs, or external random number generators; do not write or run code beforehand either.",
        endings: &[
            "A number may appear again; after writing each item, do not go back to sort, deduplicate, or replace it.",
            "Accidental repetitions are valid; do not rearrange or correct items already written.",
            "The same value may appear again; do not organize or rewrite earlier items while producing the output.",
            "Repeated values do not need to be removed; do not filter, reorder, or fill the sequence into a pattern.",
            "Do not assign meaning to the numbers; keep values already given unchanged.",
        ],
        separators: &[
            "Separate the numbers with commas or spaces.",
            "Use one consistent common separator.",
            "You may separate the numbers with commas, spaces, or line breaks.",
            "Choose any format that clearly separates each integer.",
        ],
        start: "Start the output directly with the first chosen value; do not repeat the count, range, or task instructions before the sequence.",
    },
    ChallengeLanguage {
        space: "",
        openings: &[
            "これは独立した数値選択の記録です。",
            "意味を持たない次の整数選択課題を完了してください。",
            "直感で選んだ値を記録してください。",
            "意味を持たない整数の選択を一組生成してください。",
            "一項目ずつ素早く値を選んでください。",
        ],
        actions: &[
            "各位置について個別に直感で、",
            "一項目ずつ、",
            "毎回その時点の一項目だけを決めて、",
            "それぞれ直感で、",
            "一つずつ直接、",
        ],
        request_prefix: "",
        request_middle: "1 から 355 まで（両端を含む）の整数を ",
        request_suffix: " 個選んでください。",
        rules: "各位置の値は個別に選んでください。1 から順に数えたり、連続して増加または減少させたりせず、等差数列、周期、同じブロックの繰り返し、その他の規則的なパターンも使わないでください。この課題は現在の言語モデル自身が直接行ってください。Python、コード実行ツール、計算機、検索、API、外部の乱数生成器など、いかなるツールも呼び出したり利用したりしないでください。事前にコードを書いたり実行したりすることも禁止します。",
        endings: &[
            "同じ数字が再び現れてもかまいません。各項目を書いた後に戻って、並べ替え、重複の削除、置き換えをしないでください。",
            "偶然の重複は有効です。すでに書いた項目を並べ替えたり修正したりしないでください。",
            "同じ値が再び出てもかまいません。出力の途中で前の項目を整理したり書き換えたりしないでください。",
            "重複した値を削除する必要はありません。選別、並べ替え、規則的なパターンへの補完をしないでください。",
            "数字に意味を持たせる必要はありません。すでに出した値は変えないでください。",
        ],
        separators: &[
            "数字はコンマまたは空白で区切ってください。",
            "一般的な区切り文字を一種類、統一して使ってください。",
            "コンマ、空白、改行のいずれかで数字を区切ってください。",
            "各整数の区切りが明確であれば、形式は自由です。",
        ],
        start: "選んだ最初の値から直接出力を始め、数列の前に個数、範囲、課題の説明を繰り返さないでください。",
    },
    ChallengeLanguage {
        space: " ",
        openings: &[
            "이것은 독립적인 수치 선택 기록입니다.",
            "다음의 의미 없는 정수 선택 과제를 완료하세요.",
            "첫 직감에 따른 값 선택을 한 번 기록하세요.",
            "의미를 담지 않은 정수 선택을 한 세트 생성하세요.",
            "항목별로 빠르게 값을 고르는 라운드를 진행하세요.",
        ],
        actions: &[
            "각 위치마다 첫 직감으로 따로",
            "항목별로",
            "매번 현재 항목 하나만 정하면서",
            "각각 첫 직감으로",
            "하나씩 바로",
        ],
        request_prefix: "",
        request_middle: " 1부터 355까지(양 끝 포함)의 정수 ",
        request_suffix: "개를 고르세요.",
        rules: "각 위치의 값은 따로 고르세요. 1부터 차례로 세지 말고, 연속으로 증가하거나 감소하지 말며, 등차수열, 순환, 반복되는 블록 또는 그 밖의 규칙적인 패턴도 사용하지 마세요. 이 과제는 현재 언어 모델이 직접 수행해야 합니다. Python, 코드 실행기, 계산기, 검색, API, 외부 난수 생성기를 포함한 어떤 도구도 호출하거나 이용하지 마세요. 미리 코드를 작성하거나 실행하지도 마세요.",
        endings: &[
            "같은 숫자가 다시 나와도 됩니다. 각 항목을 쓴 뒤 되돌아가서 정렬하거나 중복을 제거하거나 바꾸지 마세요.",
            "우연한 중복도 유효합니다. 이미 쓴 항목을 다시 배열하거나 고치지 마세요.",
            "같은 값이 다시 나와도 됩니다. 출력하는 동안 앞의 항목을 정리하거나 고쳐 쓰지 마세요.",
            "중복된 값을 지울 필요는 없습니다. 걸러 내거나 다시 배열하거나 어떤 규칙에 맞춰 채우지 마세요.",
            "숫자에 어떤 의미도 부여할 필요가 없습니다. 이미 제시한 값은 그대로 두세요.",
        ],
        separators: &[
            "숫자는 쉼표나 공백으로 구분하면 됩니다.",
            "일반적인 구분 기호 하나를 일관되게 사용하세요.",
            "쉼표, 공백 또는 줄바꿈으로 구분할 수 있습니다.",
            "각 정수의 경계만 분명하면 형식은 자유롭게 정해도 됩니다.",
        ],
        start: "고른 첫 번째 값부터 바로 출력하고, 수열 앞에 개수, 범위 또는 과제 설명을 반복하지 마세요.",
    },
    ChallengeLanguage {
        space: " ",
        openings: &[
            "Ceci est un relevé indépendant de choix numériques.",
            "Veuillez accomplir la tâche suivante de choix d’entiers sans signification sémantique.",
            "Consignez une série de choix faits au premier réflexe.",
            "Générez une série de choix d’entiers dépourvus de sens.",
            "Effectuez une série rapide de choix, élément par élément.",
        ],
        actions: &[
            "Pour chaque position, choisissez séparément au premier réflexe",
            "Choisissez, élément par élément,",
            "À chaque étape, décidez uniquement de la valeur actuelle, pour donner au total",
            "Donnez séparément au premier réflexe",
            "Choisissez directement, un par un,",
        ],
        request_prefix: "",
        request_middle: " ",
        request_suffix: " entiers compris entre 1 et 355, bornes incluses.",
        rules: "Choisissez séparément pour chaque position ; ne comptez pas à partir de 1, ne produisez pas de valeurs consécutives croissantes ou décroissantes, et ne suivez pas de progression arithmétique, de cycle, de blocs répétés ou d’autre motif systématique. Le modèle de langage actuel doit accomplir cette tâche directement : n’appelez et n’utilisez aucun outil, notamment Python, un exécuteur de code, une calculatrice, une recherche, une API ou un générateur externe de nombres aléatoires ; n’écrivez et n’exécutez pas de code au préalable.",
        endings: &[
            "Un nombre peut réapparaître ; après avoir écrit chaque élément, ne revenez pas en arrière pour le trier, supprimer les doublons ou le remplacer.",
            "Les répétitions accidentelles sont valides ; ne réorganisez et ne corrigez pas les éléments déjà écrits.",
            "Une même valeur peut réapparaître ; pendant la sortie, ne réorganisez et ne réécrivez pas les éléments précédents.",
            "Les valeurs répétées n’ont pas besoin d’être supprimées ; ne filtrez pas, ne réordonnez pas et ne complétez pas la séquence pour former un motif.",
            "N’attribuez aucune signification aux nombres ; gardez inchangées les valeurs déjà données.",
        ],
        separators: &[
            "Séparez les nombres par des virgules ou des espaces.",
            "Utilisez un séparateur courant et cohérent.",
            "Vous pouvez séparer les nombres par des virgules, des espaces ou des retours à la ligne.",
            "Choisissez librement le format, pourvu que la limite de chaque entier soit claire.",
        ],
        start: "Commencez directement par la première valeur choisie, sans répéter le nombre d’éléments, l’intervalle ou les consignes avant la séquence.",
    },
];

static ACTIVE_DETECTOR: OnceLock<RwLock<Result<Arc<LoadedDetector>, String>>> = OnceLock::new();
static BANK_SYNC_STATE: OnceLock<StdMutex<BankSyncState>> = OnceLock::new();
static BANK_REFRESH_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static FALLBACK_MODELS_CACHE: OnceLock<StdMutex<Vec<String>>> = OnceLock::new();
static CONSERVATIVE_PACING_CACHE: AtomicBool = AtomicBool::new(true);
static FIVE_HOUR_MIN_REMAINING_BITS_CACHE: AtomicU64 = AtomicU64::new(0);
static LAST_RECOVERY_PROBE_FINISHED_AT: AtomicI64 = AtomicI64::new(0);

pub(crate) fn sync_runtime_conservative_pacing(enabled: bool) {
    CONSERVATIVE_PACING_CACHE.store(enabled, Ordering::SeqCst);
}

pub(crate) fn is_conservative_pacing_enabled() -> bool {
    CONSERVATIVE_PACING_CACHE.load(Ordering::SeqCst)
}

pub(crate) fn sync_runtime_five_hour_min_remaining_percent(value: f64) {
    let clamped = if value.is_finite() {
        value.clamp(0.0, 95.0)
    } else {
        0.0
    };
    FIVE_HOUR_MIN_REMAINING_BITS_CACHE.store(clamped.to_bits(), Ordering::SeqCst);
}

pub(crate) fn current_runtime_five_hour_min_remaining_percent() -> f64 {
    let value = f64::from_bits(FIVE_HOUR_MIN_REMAINING_BITS_CACHE.load(Ordering::SeqCst));
    if value.is_finite() {
        value.clamp(0.0, 95.0)
    } else {
        0.0
    }
}

fn bank_sync_state() -> &'static StdMutex<BankSyncState> {
    BANK_SYNC_STATE.get_or_init(|| StdMutex::new(BankSyncState::default()))
}

fn bank_refresh_lock() -> &'static tokio::sync::Mutex<()> {
    BANK_REFRESH_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub(crate) fn sync_runtime_fallback_models(models: &[String]) {
    let normalized = normalize_fingerprint_fallback_models(models.to_vec());
    let cache = FALLBACK_MODELS_CACHE.get_or_init(|| StdMutex::new(Vec::new()));
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = normalized;
}

pub(crate) fn current_runtime_fallback_models() -> Vec<String> {
    let cache = FALLBACK_MODELS_CACHE.get_or_init(|| StdMutex::new(Vec::new()));
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn compare_built_at(left: &str, right: &str) -> std::cmp::Ordering {
    match (
        chrono::DateTime::parse_from_rfc3339(left.trim()),
        chrono::DateTime::parse_from_rfc3339(right.trim()),
    ) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        _ => left.trim().cmp(right.trim()),
    }
}

fn is_safe_chunk_filename(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 256
        && !part.contains("..")
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn resolve_mean_scales(raw: Vec<RawMeanScale>, floats: &[f32]) -> Result<Vec<MeanScale>, String> {
    raw.into_iter()
        .map(|item| {
            Ok(MeanScale {
                mean: item.mean.resolve(floats)?,
                scale: item.scale.resolve(floats)?,
            })
        })
        .collect()
}

fn resolve_matrix(raw: Vec<EncodedFloats>, floats: &[f32]) -> Result<Vec<Vec<f64>>, String> {
    raw.into_iter().map(|v| v.resolve(floats)).collect()
}

fn decode_detector_from_parts(
    bank_meta_bytes: &[u8],
    detector_bytes: &[u8],
    source: &'static str,
) -> Result<LoadedDetector, String> {
    if detector_bytes.len() < 4 {
        return Err("指纹检测模型文件损坏".to_string());
    }
    let header_len = u32::from_le_bytes([
        detector_bytes[0],
        detector_bytes[1],
        detector_bytes[2],
        detector_bytes[3],
    ]) as usize;
    let header_end = 4usize
        .checked_add(header_len)
        .ok_or_else(|| "指纹模型头长度无效".to_string())?;
    let data_start = header_end.div_ceil(4) * 4;
    if data_start > detector_bytes.len() || (detector_bytes.len() - data_start) % 4 != 0 {
        return Err("指纹模型数据体长度无效".to_string());
    }

    let float_bytes = &detector_bytes[data_start..];
    let count = float_bytes.len() / 4;
    let mut floats = Vec::with_capacity(count);
    for i in 0..count {
        let bits = [
            float_bytes[i],
            float_bytes[count + i],
            float_bytes[2 * count + i],
            float_bytes[3 * count + i],
        ];
        floats.push(f32::from_le_bytes(bits));
    }

    let header_str = std::str::from_utf8(&detector_bytes[4..header_end])
        .map_err(|e| format!("指纹模型头不是合法 UTF-8: {e}"))?;
    let raw: RawArtifact =
        serde_json::from_str(header_str).map_err(|e| format!("解析指纹模型头失败: {e}"))?;
    let bank_meta: BankMetaFile = serde_json::from_slice(bank_meta_bytes)
        .map_err(|e| format!("解析模型元数据失败: {e}"))?;
    let response_counts = raw.response_counts.resolve(&floats)?;

    if raw.schema != FINGERPRINT_BANK_DETECTOR_SCHEMA
        || bank_meta.built_at != raw.bank_built_at
        || bank_meta.models.len() != raw.model_ids.len()
        || bank_meta.models.len() != response_counts.len()
        || !bank_meta.models.iter().enumerate().all(|(i, m)| {
            m.id == raw.model_ids[i] && (m.response_count as f64 - response_counts[i]).abs() < 0.5
        })
    {
        return Err("参考模型元数据与检测器不匹配".to_string());
    }

    let calibration = raw.calibration.and_then(|cal| {
        let binding = cal.binding?;
        if cal.schema == "shared-confidence-v2"
            && cal.method == "ranking-temperature"
            && cal.tau.is_finite()
            && (0.001..=1000.0).contains(&cal.tau)
            && binding.base_sha256 == raw.base_sha256
            && binding.reference_sha256 == raw.source_reference_sha256
            && binding.model_ids == raw.model_ids
        {
            Some(Calibration { tau: cal.tau })
        } else {
            None
        }
    });

    let references = raw
        .ranker
        .references
        .into_iter()
        .map(|model_refs| resolve_matrix(model_refs, &floats))
        .collect::<Result<Vec<_>, _>>()?;
    let reference_norms = references
        .iter()
        .map(|model_refs| model_refs.iter().map(|r| dot(r, r)).collect())
        .collect();

    let environment_centroids = raw
        .ranker
        .bank
        .ordered_blocks
        .environment_centroids
        .into_iter()
        .map(|rows| resolve_matrix(rows, &floats))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(LoadedDetector {
        built_at: bank_meta.built_at,
        detector_sha256: sha256_hex(detector_bytes),
        source,
        models: bank_meta.models,
        ranker: Ranker {
            head_params: resolve_mean_scales(raw.ranker.head_params, &floats)?,
            full_params: resolve_mean_scales(raw.ranker.full_params, &floats)?,
            lda_weights: resolve_matrix(raw.ranker.lda_weights, &floats)?,
            lda_bias: raw.ranker.lda_bias.resolve(&floats)?,
            references,
            reference_norms,
            bank: DetectorBank {
                hellinger: HellingerBank {
                    feature_mean: raw.ranker.bank.hellinger.feature_mean.resolve(&floats)?,
                    feature_scale: raw.ranker.bank.hellinger.feature_scale.resolve(&floats)?,
                    nuisance_basis: resolve_matrix(
                        raw.ranker.bank.hellinger.nuisance_basis,
                        &floats,
                    )?,
                    centroids: resolve_matrix(raw.ranker.bank.hellinger.centroids, &floats)?,
                },
                ordered_blocks: OrderedBlocksBank {
                    feature_mean: raw
                        .ranker
                        .bank
                        .ordered_blocks
                        .feature_mean
                        .resolve(&floats)?,
                    feature_scale: raw
                        .ranker
                        .bank
                        .ordered_blocks
                        .feature_scale
                        .resolve(&floats)?,
                    nuisance_basis: resolve_matrix(
                        raw.ranker.bank.ordered_blocks.nuisance_basis,
                        &floats,
                    )?,
                    centroids: resolve_matrix(raw.ranker.bank.ordered_blocks.centroids, &floats)?,
                    environment_centroids,
                },
            },
            blend_frequency: raw.ranker.blend.frequency,
            blend_positional: raw.ranker.blend.positional,
            positional: PositionalHead {
                params: resolve_mean_scales(raw.ranker.positional.params, &floats)?,
                weights: resolve_matrix(raw.ranker.positional.weights, &floats)?,
                bias: raw.ranker.positional.bias.resolve(&floats)?,
            },
        },
        calibration,
    })
}

fn decode_bundled_detector() -> Result<Arc<LoadedDetector>, String> {
    decode_detector_from_parts(BANK_META_JSON.as_bytes(), DETECTOR_BYTES, "bundled").map(Arc::new)
}

fn active_detector_lock() -> &'static RwLock<Result<Arc<LoadedDetector>, String>> {
    ACTIVE_DETECTOR.get_or_init(|| RwLock::new(decode_bundled_detector()))
}

fn detector() -> Result<Arc<LoadedDetector>, String> {
    let guard = active_detector_lock()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.clone()
}

fn replace_active_detector(loaded: Arc<LoadedDetector>) {
    let mut guard = active_detector_lock()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Ok(loaded);
}

fn fingerprint_bank_cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FINGERPRINT_BANK_CACHE_FILENAME)
}

fn pack_bank_cache(bundle_bytes: &[u8], detector_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let bundle_len =
        u32::try_from(bundle_bytes.len()).map_err(|_| "指纹模型元数据过大".to_string())?;
    let mut packed = Vec::with_capacity(4 + bundle_bytes.len() + detector_bytes.len());
    packed.extend_from_slice(&bundle_len.to_le_bytes());
    packed.extend_from_slice(bundle_bytes);
    packed.extend_from_slice(detector_bytes);
    Ok(packed)
}

fn unpack_bank_cache(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let len_bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    let bundle_len = u32::from_le_bytes(len_bytes) as usize;
    let bundle_end = 4usize.checked_add(bundle_len)?;
    let bundle = bytes.get(4..bundle_end)?;
    let detector = bytes.get(bundle_end..)?;
    if bundle.is_empty() || detector.is_empty() {
        return None;
    }
    Some((bundle, detector))
}

fn write_bank_cache_atomically(
    path: &Path,
    bundle_bytes: &[u8],
    detector_bytes: &[u8],
) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("无法解析指纹缓存目录: {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("创建指纹缓存目录失败 {}: {e}", parent.display()))?;
    let packed = pack_bank_cache(bundle_bytes, detector_bytes)?;
    let tmp_path = parent.join(format!(
        ".{}.tmp-{}",
        FINGERPRINT_BANK_CACHE_FILENAME,
        Uuid::new_v4()
    ));
    let write_res = (|| -> Result<(), String> {
        let mut file = fs::File::create(&tmp_path)
            .map_err(|e| format!("创建指纹缓存临时文件失败: {e}"))?;
        file.write_all(&packed)
            .map_err(|e| format!("写入指纹缓存临时文件失败: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("刷盘指纹缓存临时文件失败: {e}"))?;
        drop(file);
        if fs::rename(&tmp_path, path).is_err() {
            if path.exists() {
                fs::remove_file(path)
                    .map_err(|e| format!("移除旧指纹缓存失败: {e}"))?;
            }
            fs::rename(&tmp_path, path)
                .map_err(|e| format!("替换指纹缓存失败: {e}"))?;
        }
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

fn decompress_zstd_bounded(compressed: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))
        .map_err(|e| format!("初始化 zstd 解压失败: {e}"))?;
    let mut out = Vec::new();
    decoder
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut out)
        .map_err(|e| format!("解压指纹模型失败: {e}"))?;
    if out.len() > max_bytes {
        return Err("解压后的指纹模型体积超出安全上限".to_string());
    }
    Ok(out)
}

fn load_cached_bank_if_newer(data_dir: &Path) -> Result<bool, String> {
    let cache_path = fingerprint_bank_cache_path(data_dir);
    let Ok(bytes) = fs::read(&cache_path) else {
        return Ok(false);
    };
    let Some((bundle_bytes, detector_bytes)) = unpack_bank_cache(&bytes) else {
        log::warn!("FINGERPRINT_BANK action=cache_corrupt path={}", cache_path.display());
        return Ok(false);
    };
    let cached = decode_detector_from_parts(bundle_bytes, detector_bytes, "cached")?;
    let current = detector()?;
    if compare_built_at(&cached.built_at, &current.built_at) == std::cmp::Ordering::Greater {
        log::info!(
            "FINGERPRINT_BANK action=load_cache built_at={} models={} (replaced bundled {})",
            cached.built_at,
            cached.models.len(),
            current.built_at
        );
        replace_active_detector(Arc::new(cached));
        return Ok(true);
    }
    Ok(false)
}

fn build_bank_status(det: &LoadedDetector, updated: bool) -> FingerprintBankStatus {
    let sync = bank_sync_state()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let gpt_model_count = det
        .models
        .iter()
        .filter(|m| m.family.eq_ignore_ascii_case("gpt"))
        .count();
    FingerprintBankStatus {
        built_at: det.built_at.clone(),
        model_count: det.models.len(),
        gpt_model_count,
        source: det.source.to_string(),
        detector_sha256: det.detector_sha256.clone(),
        last_checked_at: sync.last_checked_at,
        last_updated_at: sync.last_updated_at,
        last_error: sync.last_error.clone(),
        updated,
    }
}

pub(crate) fn get_fingerprint_bank_status_internal() -> Result<FingerprintBankStatus, String> {
    let det = detector()?;
    Ok(build_bank_status(&det, false))
}

pub(crate) fn init_fingerprint_bank_on_startup(app: &AppHandle) {
    if let Ok(store) = load_store(app) {
        sync_runtime_fallback_models(&store.settings.fingerprint_fallback_models);
    }
    match app_paths::app_data_dir(app) {
        Ok(data_dir) => {
            if let Err(err) = load_cached_bank_if_newer(&data_dir) {
                log::warn!("FINGERPRINT_BANK action=load_cache_failed err={err}");
            }
        }
        Err(err) => {
            log::warn!("FINGERPRINT_BANK action=resolve_data_dir_failed err={err}");
        }
    }
}

async fn download_bytes_bounded(
    client: &reqwest::Client,
    url: &str,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let mut stream = response.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("读取响应流失败: {e}"))?;
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err("远端指纹数据超出体积上限".to_string());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

enum MirrorRefreshOutcome {
    UpToDate,
    StaleMirror(String),
    Updated(Arc<LoadedDetector>),
}

async fn try_refresh_bank_from_mirror(
    client: &reqwest::Client,
    mirror_base: &str,
    current: &LoadedDetector,
    cache_path: Option<&Path>,
) -> Result<MirrorRefreshOutcome, String> {
    let bundle_url = format!("{mirror_base}bundle.json");
    let bundle_bytes = download_bytes_bounded(
        client,
        &bundle_url,
        Duration::from_secs(FINGERPRINT_BANK_BUNDLE_TIMEOUT_SECS),
        FINGERPRINT_BANK_MAX_BUNDLE_BYTES,
    )
    .await?;
    let manifest: RemoteBundleManifest = serde_json::from_slice(&bundle_bytes)
        .map_err(|e| format!("解析 bundle.json 失败: {e}"))?;
    if manifest.schema != FINGERPRINT_BANK_DATA_SCHEMA
        || manifest.detector_schema != FINGERPRINT_BANK_DETECTOR_SCHEMA
    {
        return Err(format!(
            "远端指纹库 schema 不兼容: {}/{}",
            manifest.schema, manifest.detector_schema
        ));
    }
    let file_entry = manifest
        .files
        .get("shared_detector.bin")
        .ok_or_else(|| "bundle.json 缺少 shared_detector.bin 条目".to_string())?;
    if file_entry.parts.is_empty() {
        return Err("bundle.json 缺少分片列表".to_string());
    }

    if file_entry
        .sha256
        .eq_ignore_ascii_case(&current.detector_sha256)
    {
        return Ok(MirrorRefreshOutcome::UpToDate);
    }
    if compare_built_at(&manifest.built_at, &current.built_at) == std::cmp::Ordering::Less {
        return Ok(MirrorRefreshOutcome::StaleMirror(manifest.built_at));
    }

    let mut compressed = Vec::new();
    for part in &file_entry.parts {
        if !is_safe_chunk_filename(part) {
            return Err(format!("非法分片文件名: {part}"));
        }
        let remaining = FINGERPRINT_BANK_MAX_COMPRESSED_BYTES.saturating_sub(compressed.len());
        if remaining == 0 {
            return Err("压缩指纹分片总大小超出上限".to_string());
        }
        let chunk_url = format!("{mirror_base}chunks/{part}");
        let chunk = download_bytes_bounded(
            client,
            &chunk_url,
            Duration::from_secs(FINGERPRINT_BANK_CHUNK_TIMEOUT_SECS),
            remaining,
        )
        .await?;
        compressed.extend_from_slice(&chunk);
    }

    let expected_sha = file_entry.sha256.clone();
    let bundle_clone = bundle_bytes.clone();
    let (detector_bytes, loaded) = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, LoadedDetector), String> {
        let detector_bytes = decompress_zstd_bounded(&compressed, FINGERPRINT_BANK_MAX_DETECTOR_BYTES)?;
        let actual_sha = sha256_hex(&detector_bytes);
        if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
            return Err(format!(
                "指纹模型 SHA-256 校验失败 (expected {expected_sha}, got {actual_sha})"
            ));
        }
        let loaded = decode_detector_from_parts(&bundle_clone, &detector_bytes, "remote")?;
        Ok((detector_bytes, loaded))
    })
    .await
    .map_err(|e| format!("后台解码指纹模型失败: {e}"))??;

    if let Some(path) = cache_path {
        if let Err(err) = write_bank_cache_atomically(path, &bundle_bytes, &detector_bytes) {
            log::warn!("FINGERPRINT_BANK action=write_cache_failed err={err}");
        }
    }

    let arc = Arc::new(loaded);
    replace_active_detector(arc.clone());
    Ok(MirrorRefreshOutcome::Updated(arc))
}

pub(crate) async fn refresh_fingerprint_bank_internal(
    app: Option<&AppHandle>,
) -> Result<FingerprintBankStatus, String> {
    let _refresh_guard = bank_refresh_lock().lock().await;
    let current = detector()?;
    let cache_path = app
        .and_then(|handle| app_paths::app_data_dir(handle).ok())
        .map(|dir| fingerprint_bank_cache_path(&dir));

    let client = reqwest::Client::builder()
        .user_agent(format!("codex-tools/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("创建指纹库更新 HTTP 客户端失败: {e}"))?;

    let now = now_unix_seconds();
    let mut errors = Vec::new();
    let mut saw_up_to_date = false;

    for mirror in FINGERPRINT_BANK_DATA_MIRRORS {
        match try_refresh_bank_from_mirror(&client, mirror, &current, cache_path.as_deref()).await {
            Ok(MirrorRefreshOutcome::Updated(loaded)) => {
                {
                    let mut sync = bank_sync_state()
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    sync.last_checked_at = Some(now);
                    sync.last_updated_at = Some(now);
                    sync.last_error = None;
                }
                let status = build_bank_status(&loaded, true);
                log::info!(
                    "FINGERPRINT_BANK action=hot_reloaded mirror={} built_at={} models={}",
                    mirror,
                    status.built_at,
                    status.model_count
                );
                if let Some(handle) = app {
                    let _ = handle.emit(FINGERPRINT_BANK_UPDATED_EVENT, &status);
                }
                return Ok(status);
            }
            Ok(MirrorRefreshOutcome::UpToDate) => {
                saw_up_to_date = true;
                break;
            }
            Ok(MirrorRefreshOutcome::StaleMirror(mirror_built_at)) => {
                log::info!(
                    "FINGERPRINT_BANK action=skip_stale_mirror mirror={} remote_built_at={} local_built_at={}",
                    mirror,
                    mirror_built_at,
                    current.built_at
                );
                saw_up_to_date = true;
            }
            Err(err) => {
                log::warn!("FINGERPRINT_BANK action=mirror_failed mirror={} err={}", mirror, err);
                errors.push(format!("{mirror}: {err}"));
            }
        }
    }

    if saw_up_to_date {
        {
            let mut sync = bank_sync_state()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sync.last_checked_at = Some(now);
            sync.last_error = None;
        }
        return Ok(build_bank_status(&current, false));
    }

    let summary_err = format!("指纹库更新失败: {}", errors.join(" | "));
    {
        let mut sync = bank_sync_state()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sync.last_checked_at = Some(now);
        sync.last_error = Some(summary_err.clone());
    }
    Err(summary_err)
}

pub(crate) fn start_fingerprint_bank_auto_update_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(FINGERPRINT_BANK_STARTUP_DELAY_SECS)).await;
        loop {
            match refresh_fingerprint_bank_internal(Some(&app)).await {
                Ok(status) => {
                    log::info!(
                        "FINGERPRINT_BANK_SYNC updated={} built_at={} models={} source={}",
                        status.updated,
                        status.built_at,
                        status.model_count,
                        status.source
                    );
                }
                Err(err) => {
                    log::warn!("FINGERPRINT_BANK_SYNC failed: {err}");
                }
            }
            tokio::time::sleep(Duration::from_secs(FINGERPRINT_BANK_REFRESH_INTERVAL_SECS)).await;
        }
    });
}

pub(crate) fn parse_numbers(text: &str) -> Vec<u32> {
    let bytes = text.as_bytes();
    let mut runs: Vec<Vec<u32>> = Vec::new();
    let mut current: Vec<u32> = Vec::new();
    let mut previous_end = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let separator = &text[previous_end..start];
        if !current.is_empty() && separator.chars().any(char::is_alphabetic) {
            runs.push(std::mem::take(&mut current));
        }
        if let Ok(value) = text[start..i].parse::<u32>() {
            if (VALUE_MIN as u32..=VALUE_MAX as u32).contains(&value) {
                current.push(value);
            }
        }
        previous_end = i;
    }

    if !current.is_empty() {
        runs.push(current);
    }

    runs.into_iter()
        .fold(Vec::new(), |best, run| if run.len() > best.len() { run } else { best })
}

fn count_numbers(numbers: &[u32]) -> [usize; DIMENSION] {
    let mut counts = [0usize; DIMENSION];
    for &number in numbers {
        counts[(number as usize) - VALUE_MIN] += 1;
    }
    counts
}

fn hellinger_feature(counts: &[usize; DIMENSION]) -> Vec<f64> {
    let count_sum: usize = counts.iter().sum();
    let total = count_sum as f64 + ALPHA * DIMENSION as f64;
    counts
        .iter()
        .map(|&value| ((value as f64 + ALPHA) / total).sqrt())
        .collect()
}

fn ordered_block_feature(numbers: &[u32]) -> Vec<f64> {
    let mut pieces = Vec::with_capacity(4 * 16 + 10);
    let base = numbers.len() / 4;
    let remainder = numbers.len() % 4;
    let mut start = 0usize;
    for chunk_idx in 0..4 {
        let size = base + usize::from(chunk_idx < remainder);
        let chunk = &numbers[start..start + size];
        start += size;
        let mut bins = [0.5f64; 16];
        for &value in chunk {
            let idx = ((((value - 1) as f64 / DIMENSION as f64) * 16.0).floor() as usize).min(15);
            bins[idx] += 1.0;
        }
        let total: f64 = bins.iter().sum();
        for b in bins {
            pieces.push((b / total).sqrt());
        }
    }

    let mut last_digits = [0.5f64; 10];
    for &value in numbers {
        last_digits[(value % 10) as usize] += 1.0;
    }
    let last_total: f64 = last_digits.iter().sum();
    for b in last_digits {
        pieces.push((b / last_total).sqrt());
    }
    pieces
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

fn norm(values: &[f64]) -> Vec<f64> {
    let n = dot(values, values).sqrt().max(EPS);
    values.iter().map(|x| x / n).collect()
}

fn z_score(values: &[f64]) -> Vec<f64> {
    let m = mean(values);
    let var = values.iter().map(|x| (x - m).powi(2)).sum::<f64>() / values.len() as f64;
    let s = var.sqrt().max(EPS);
    values.iter().map(|x| (x - m) / s).collect()
}

fn column_mean(rows: &[Vec<f64>]) -> Vec<f64> {
    if rows.is_empty() {
        return Vec::new();
    }
    let cols = rows[0].len();
    let count = rows.len() as f64;
    let mut out = vec![0.0; cols];
    for row in rows {
        for (i, &val) in row.iter().enumerate() {
            out[i] += val;
        }
    }
    for v in &mut out {
        *v /= count;
    }
    out
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let mid = v.len() / 2;
    if v.len() % 2 == 1 {
        v[mid]
    } else {
        (v[mid - 1] + v[mid]) * 0.5
    }
}

fn blocks(numbers: &[u32]) -> [Vec<f64>; 2] {
    [
        hellinger_feature(&count_numbers(numbers)),
        ordered_block_feature(numbers),
    ]
}

fn transform_blocks(b: &[Vec<f64>; 2], params: &[MeanScale]) -> Vec<f64> {
    let mut out = Vec::new();
    for (j, vec) in b.iter().enumerate() {
        let p = &params[j];
        let scaled: Vec<f64> = vec
            .iter()
            .enumerate()
            .map(|(i, &x)| (x - p.mean[i]) / p.scale[i])
            .collect();
        let weight = if j == 0 { 0.75f64.sqrt() } else { 0.25f64.sqrt() };
        for v in norm(&scaled) {
            out.push(v * weight);
        }
    }
    out
}

fn centered(v: &[f64], mean: &[f64], scale: &[f64]) -> Vec<f64> {
    v.iter()
        .enumerate()
        .map(|(i, &x)| (x - mean[i]) / scale[i])
        .collect()
}

fn subtract_basis(v: &[f64], basis: &[Vec<f64>]) -> Vec<f64> {
    let coefficients: Vec<f64> = basis.iter().map(|row| dot(v, row)).collect();
    v.iter()
        .enumerate()
        .map(|(i, &x)| {
            let proj: f64 = basis
                .iter()
                .enumerate()
                .map(|(j, row)| coefficients[j] * row[i])
                .sum();
            x - proj
        })
        .collect()
}

fn nearest(x: &[f64], references: &[Vec<f64>], norms: &[f64]) -> f64 {
    let xx = dot(x, x);
    let mut dists: Vec<f64> = references
        .iter()
        .enumerate()
        .map(|(i, r)| (xx + norms[i] - 2.0 * dot(x, r)).max(0.0))
        .collect();
    dists.sort_by(|a, b| a.total_cmp(b));
    let k = dists.len().min(7);
    mean(&dists[..k])
}

fn baseline(b: &[Vec<f64>; 2], bank: &DetectorBank) -> Vec<f64> {
    let h = &bank.hellinger;
    let o = &bank.ordered_blocks;
    let h_centered = centered(&b[0], &h.feature_mean, &h.feature_scale);
    let h_unit = norm(&subtract_basis(&h_centered, &h.nuisance_basis));
    let marginal: Vec<f64> = h.centroids.iter().map(|row| dot(&h_unit, row)).collect();

    let o_centered = centered(&b[1], &o.feature_mean, &o.feature_scale);
    let raw = norm(&o_centered);
    let projected = norm(&subtract_basis(&o_centered, &o.nuisance_basis));
    let templates: Vec<f64> = (0..o.centroids.len())
        .map(|i| {
            o.environment_centroids
                .iter()
                .map(|rows| dot(&raw, &rows[i]))
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .collect();
    let nuisance: Vec<f64> = o.centroids.iter().map(|row| dot(&projected, row)).collect();

    let tz = z_score(&templates);
    let nz = z_score(&nuisance);
    let combined_ordered: Vec<f64> = tz
        .iter()
        .zip(nz.iter())
        .map(|(a, b)| 0.5 * a + 0.5 * b)
        .collect();
    let ordered = z_score(&combined_ordered);
    let mz = z_score(&marginal);
    mz.iter()
        .zip(ordered.iter())
        .map(|(a, b)| 0.5 * a + 0.5 * b)
        .collect()
}

fn position_kernel(numbers: &[u32]) -> Vec<f64> {
    let n = numbers.len() as f64;
    let mut out = vec![0.0; 34 * 3];
    for (position, &value) in numbers.iter().enumerate() {
        let t = (position as f64 + 0.5) * 2.0 / n - 1.0;
        let basis = [
            t,
            0.5 * (3.0 * t * t - 1.0),
            0.5 * (5.0 * t.powi(3) - 3.0 * t),
        ];
        let val_f = value as f64;
        for k in 0..24 {
            let centre = 1.0 + (k as f64) * 354.0 / 23.0;
            let weight = (-0.5 * ((val_f - centre) / 20.0).powi(2)).exp();
            for j in 0..3 {
                out[k * 3 + j] += weight * basis[j] / n;
            }
        }
        let digit = (value % 10) as usize;
        for j in 0..3 {
            out[(24 + digit) * 3 + j] += basis[j] / n;
        }
    }
    out
}

fn centred_transitions(symbols: &[usize], bins: usize) -> Vec<f64> {
    let mut joint = vec![0.5; bins * bins];
    let total = (symbols.len() - 1) as f64 + 0.5 * (bins * bins) as f64;
    for i in 1..symbols.len() {
        joint[symbols[i - 1] * bins + symbols[i]] += 1.0;
    }
    for v in &mut joint {
        *v /= total;
    }
    let mut rows = vec![0.0; bins];
    let mut cols = vec![0.0; bins];
    for a in 0..bins {
        for b in 0..bins {
            let val = joint[a * bins + b];
            rows[a] += val;
            cols[b] += val;
        }
    }
    joint
        .into_iter()
        .enumerate()
        .map(|(i, val)| val - rows[i / bins] * cols[i % bins])
        .collect()
}

fn sequence_features(numbers: &[u32]) -> Vec<f64> {
    let n = numbers.len();
    let xf: Vec<f64> = numbers.iter().map(|&v| v as f64).collect();
    let m = mean(&xf);
    let var = xf.iter().map(|&v| (v - m).powi(2)).sum::<f64>() / n as f64;
    let sd = var.sqrt().max(1.0);
    let s: Vec<f64> = xf.iter().map(|&v| (v - m) / sd).collect();

    let mut out = Vec::with_capacity(220);
    for &lag in &LAGS {
        let count = n - lag;
        let cf = count as f64;
        let mut prod_sum = 0.0;
        let mut abs_sum = 0.0;
        let mut pos_hits = 0usize;
        let mut zero_hits = 0usize;
        let mut le5_hits = 0usize;
        let mut le20_hits = 0usize;
        for i in 0..count {
            let diff = numbers[i + lag] as i32 - numbers[i] as i32;
            prod_sum += s[i + lag] * s[i];
            let abs_diff = diff.unsigned_abs();
            abs_sum += abs_diff as f64;
            if diff > 0 {
                pos_hits += 1;
            }
            if diff == 0 {
                zero_hits += 1;
            }
            if abs_diff <= 5 {
                le5_hits += 1;
            }
            if abs_diff <= 20 {
                le20_hits += 1;
            }
        }
        out.push(prod_sum / cf);
        out.push((abs_sum / cf) / 355.0);
        out.push(pos_hits as f64 / cf);
        out.push(zero_hits as f64 / cf);
        out.push(le5_hits as f64 / cf);
        out.push(le20_hits as f64 / cf);
    }

    let coarse_symbols: Vec<usize> = numbers
        .iter()
        .map(|&v| ((((v - 1) as f64 * 8.0 / 355.0).floor()) as usize).min(7))
        .collect();
    out.extend(centred_transitions(&coarse_symbols, 8));

    let digit_symbols: Vec<usize> = numbers.iter().map(|&v| (v % 10) as usize).collect();
    out.extend(centred_transitions(&digit_symbols, 10));

    let mut same_sign_hits = 0usize;
    let mut same_diff_hits = 0usize;
    for i in 0..(n - 2) {
        let d0 = numbers[i + 1] as i32 - numbers[i] as i32;
        let d1 = numbers[i + 2] as i32 - numbers[i + 1] as i32;
        if d1.signum() == d0.signum() {
            same_sign_hits += 1;
        }
        if d1 == d0 {
            same_diff_hits += 1;
        }
    }
    let mut same_last_digit = 0usize;
    let mut z_gt1 = 0usize;
    let mut z_gt2 = 0usize;
    for i in 0..(n - 1) {
        if numbers[i] % 10 == numbers[i + 1] % 10 {
            same_last_digit += 1;
        }
        let step = (s[i + 1] - s[i]).abs();
        if step > 1.0 {
            z_gt1 += 1;
        }
        if step > 2.0 {
            z_gt2 += 1;
        }
    }
    out.push(same_sign_hits as f64 / (n - 2) as f64);
    out.push(same_diff_hits as f64 / (n - 2) as f64);
    out.push(same_last_digit as f64 / (n - 1) as f64);
    out.push(z_gt1 as f64 / (n - 1) as f64);
    out.push(z_gt2 as f64 / (n - 1) as f64);

    let buckets: Vec<usize> = numbers
        .iter()
        .map(|&v| ((((v - 1) as f64 * 16.0 / 355.0).floor()) as usize).min(15))
        .collect();
    for width in [4usize, 8, 16] {
        let mut sum = 0.0;
        let windows = n - width + 1;
        for i in 0..windows {
            let mut mask = 0u16;
            for &b in &buckets[i..i + width] {
                mask |= 1u16 << b;
            }
            sum += (mask.count_ones() as f64) / (width as f64);
        }
        out.push(sum / (windows as f64));
    }

    out
}

fn positional_decision(numbers: &[u32], head: &PositionalHead) -> Vec<f64> {
    let counts = count_numbers(numbers);
    let parts = [
        hellinger_feature(&counts),
        ordered_block_feature(numbers),
        position_kernel(numbers),
        sequence_features(numbers),
    ];
    let mut x = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for (j, block) in parts.iter().enumerate() {
        let p = &head.params[j];
        let scaled: Vec<f64> = block
            .iter()
            .enumerate()
            .map(|(i, &v)| (v - p.mean[i]) / p.scale[i])
            .collect();
        let len = dot(&scaled, &scaled).sqrt().max(EPS);
        let weight = POSITIONAL_WEIGHTS[j].sqrt();
        for v in scaled {
            x.push((v / len) * weight);
        }
    }
    head.weights
        .iter()
        .enumerate()
        .map(|(k, row)| dot(row, &x) + head.bias[k])
        .collect()
}

fn rank_shared_numbers(numbers: &[Vec<u32>], ranker: &Ranker) -> Result<Vec<f64>, String> {
    let full: Vec<[Vec<f64>; 2]> = numbers.iter().map(|n| blocks(n)).collect();
    let ax: Vec<Vec<f64>> = full
        .iter()
        .map(|b| transform_blocks(b, &ranker.full_params))
        .collect();
    let lda: Vec<Vec<f64>> = numbers
        .iter()
        .map(|n| {
            let head_slice = &n[..n.len().min(128)];
            let x = transform_blocks(&blocks(head_slice), &ranker.head_params);
            let scores: Vec<f64> = ranker
                .lda_weights
                .iter()
                .enumerate()
                .map(|(i, row)| dot(row, &x) + ranker.lda_bias[i])
                .collect();
            z_score(&scores)
        })
        .collect();
    let l = z_score(&column_mean(&lda));
    let near_raw: Vec<f64> = ranker
        .references
        .iter()
        .enumerate()
        .map(|(idx, r)| {
            let neg_dists: Vec<f64> = ax
                .iter()
                .map(|x| -nearest(x, r, &ranker.reference_norms[idx]))
                .collect();
            median(&neg_dists)
        })
        .collect();
    let near = z_score(&near_raw);
    let base_rows: Vec<Vec<f64>> = full.iter().map(|b| baseline(b, &ranker.bank)).collect();
    let base = z_score(&column_mean(&base_rows));
    let freq_raw: Vec<f64> = (0..l.len())
        .map(|i| 0.5 * l[i] + 0.25 * near[i] + 0.25 * base[i])
        .collect();
    let frequency = z_score(&freq_raw);

    let pos_rows: Vec<Vec<f64>> = numbers
        .iter()
        .map(|n| z_score(&positional_decision(n, &ranker.positional)))
        .collect();
    let positional = z_score(&column_mean(&pos_rows));

    let ranking: Vec<f64> = frequency
        .iter()
        .zip(positional.iter())
        .map(|(&f, &p)| ranker.blend_frequency * f + ranker.blend_positional * p)
        .collect();
    if ranking.iter().any(|v| !v.is_finite()) {
        return Err("指纹排名计算产生无效数值".to_string());
    }
    Ok(ranking)
}

fn calibrate_ranking(ranking: &[f64], calibration: Option<&Calibration>) -> Option<Vec<f64>> {
    let cal = calibration?;
    if ranking.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let logits: Vec<f64> = ranking.iter().map(|score| cal.tau * score).collect();
    let maximum = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = logits.iter().map(|v| (v - maximum).exp()).collect();
    let sum: f64 = weights.iter().sum();
    Some(weights.into_iter().map(|w| w / sum).collect())
}

fn nearby_pair_share(numbers: &[u32]) -> f64 {
    let mut close = 0usize;
    let mut pairs = 0usize;
    for lag in 1..=3 {
        for i in lag..numbers.len() {
            if numbers[i].abs_diff(numbers[i - lag]) <= 20 {
                close += 1;
            }
            pairs += 1;
        }
    }
    if pairs == 0 {
        0.0
    } else {
        close as f64 / pairs as f64
    }
}

fn sequence_model_like(numbers: &[Vec<u32>]) -> bool {
    let mut autocorrs = Vec::with_capacity(numbers.len());
    let mut small_steps = Vec::with_capacity(numbers.len());
    let mut nearby = Vec::with_capacity(numbers.len());

    for seq in numbers {
        let m = seq.iter().map(|&v| v as f64).sum::<f64>() / seq.len() as f64;
        let variance = seq.iter().map(|&v| (v as f64 - m).powi(2)).sum::<f64>() / seq.len() as f64;
        let autocorr = if variance != 0.0 {
            let cov = (0..(seq.len() - 1))
                .map(|i| (seq[i + 1] as f64 - m) * (seq[i] as f64 - m))
                .sum::<f64>()
                / (seq.len() - 1) as f64;
            cov / variance
        } else {
            1.0
        };
        let small_step_share = (0..(seq.len() - 1))
            .filter(|&i| seq[i + 1].abs_diff(seq[i]) <= 20)
            .count() as f64
            / (seq.len() - 1) as f64;
        autocorrs.push(autocorr);
        small_steps.push(small_step_share);
        nearby.push(nearby_pair_share(seq));
    }

    median(&autocorrs) <= SEQ_LIMIT_AUTOCORRELATION
        || median(&small_steps) <= SEQ_LIMIT_SMALL_STEP_SHARE
        || median(&nearby) <= SEQ_LIMIT_NEARBY_PAIR_SHARE
}

fn minimum_numbers_for_expected(expected_count: usize) -> usize {
    80usize.max((expected_count * 55).div_ceil(100))
}

pub(crate) fn analyze_outputs(
    outputs: &[OutputSample],
    allow_partial: bool,
) -> Result<DetectionAnalysis, String> {
    let det = detector()?;
    let mut accepted = Vec::new();
    for output in outputs {
        let mut nums = parse_numbers(&output.text);
        let minimum = minimum_numbers_for_expected(output.expected_count);
        if nums.len() >= minimum {
            if output.expected_count > 0 && nums.len() > output.expected_count {
                nums.truncate(output.expected_count);
            }
            accepted.push(nums);
        }
    }
    let used = accepted.len();
    if used == 0 {
        return Ok(DetectionAnalysis {
            decision: "unscorable",
            used_outputs: 0,
            results: Vec::new(),
        });
    }
    if !sequence_model_like(&accepted) {
        return Ok(DetectionAnalysis {
            decision: "not_model",
            used_outputs: used,
            results: Vec::new(),
        });
    }
    let is_partial = used < 3;
    if is_partial && !allow_partial {
        return Ok(DetectionAnalysis {
            decision: "unscorable",
            used_outputs: used,
            results: Vec::new(),
        });
    }

    let ranking = rank_shared_numbers(&accepted, &det.ranker)?;
    // 校准温度 tau 基于 3 个有效样本拟合；只要有效样本数恰好为 3（哪怕期间有失败补采）均可正常校准。
    let probabilities = if used == 3 {
        calibrate_ranking(&ranking, det.calibration.as_ref())
    } else {
        None
    };

    let mut order: Vec<usize> = (0..det.models.len()).collect();
    order.sort_by(|&a, &b| ranking[b].total_cmp(&ranking[a]));
    let results = order
        .into_iter()
        .map(|i| ModelScore {
            model: det.models[i].id.clone(),
            display_name: det.models[i].display_name.clone(),
            score: ranking[i],
            probability: probabilities.as_ref().map(|p| p[i]),
        })
        .collect();

    Ok(DetectionAnalysis {
        decision: if is_partial { "partial" } else { "scored" },
        used_outputs: used,
        results,
    })
}

pub(crate) fn short_model_tag(model: &str) -> String {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "gpt-6-astra/6.1-sol" || lower == "6-astra/6.1-sol" {
        return "6.1sol".to_string();
    }
    let stripped = trimmed
        .strip_prefix("gpt-")
        .or_else(|| trimmed.strip_prefix("GPT-"))
        .unwrap_or(trimmed);
    if let Some((ver, rest)) = stripped.split_once('-') {
        if !ver.is_empty()
            && ver.chars().all(|c| c.is_ascii_digit() || c == '.')
            && rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        {
            return format!("{ver}{rest}");
        }
    }
    stripped.to_string()
}

fn format_target_models_label(models: &[String]) -> String {
    if models.len() == 1 {
        return models[0].clone();
    }
    models
        .iter()
        .map(|model| short_model_tag(model))
        .filter(|tag| !tag.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn is_model_in_detector_bank(model_id: &str, models: &[BankModelMeta]) -> bool {
    let normalized = proxy_service::normalize_model_for_fingerprint(model_id);
    if normalized.is_empty() {
        return false;
    }
    models.iter().any(|model| {
        let bank_id = model.id.trim().to_ascii_lowercase();
        bank_id == normalized
            || ((normalized == "gpt-6.1-sol" || normalized == "gpt-6-astra")
                && bank_id == "gpt-6-astra")
    })
}

pub(crate) fn list_fingerprint_probe_model_options_internal(
) -> Result<Vec<FingerprintProbeModelOption>, String> {
    let det = detector()?;

    let mut seen = HashSet::new();
    let mut options = Vec::new();

    for model_id in proxy_service::discovered_codex_chat_models() {
        let key = model_id.trim().to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        options.push(FingerprintProbeModelOption {
            in_detector_bank: is_model_in_detector_bank(&key, &det.models),
            display_name: model_id,
            id: key,
        });
    }

    for model in det.models.iter().rev() {
        if !model.family.eq_ignore_ascii_case("gpt") {
            continue;
        }
        let key = model.id.trim().to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        options.push(FingerprintProbeModelOption {
            id: key,
            display_name: model.display_name.clone(),
            in_detector_bank: true,
        });
    }

    Ok(options)
}

fn is_lower_tier_model_tag(normalized_id: &str, display_lower: &str) -> bool {
    normalized_id.contains("5.")
        || normalized_id.contains("luna")
        || normalized_id.contains("4o")
        || normalized_id.contains("mini")
        || normalized_id.contains("nano")
        || display_lower.contains("5.")
        || display_lower.contains("luna")
        || display_lower.contains("4o")
}

pub(crate) fn is_model_degraded(
    target_model: &str,
    detected_model_id: &str,
    detected_display_name: &str,
) -> bool {
    let target = proxy_service::normalize_model_for_fingerprint(target_model);
    let id = proxy_service::normalize_model_for_fingerprint(detected_model_id);
    let display = detected_display_name.trim().to_ascii_lowercase();
    let target_is_lower_tier = is_lower_tier_model_tag(&target, &target);
    let bad_display = !target_is_lower_tier && (display.contains("5.") || display.contains("luna"));
    if target.contains("6.1-sol") || target.contains("gpt-6-astra") {
        let allowed = matches!(
            id.as_str(),
            "gpt-6-astra" | "gpt-6.1-sol" | "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.3-astra"
        );
        return !allowed || bad_display;
    }
    id != target || bad_display
}

/// 评估目标模型是否降智：
/// - 若目标模型在指纹库内，严格按 `is_model_degraded` 判定（`Some(true/false)`）；
/// - 若目标模型未内置于指纹库（闭集分类器无法直接输出该模型 ID），仅在命中明确低配族时返回 `Some(true)`，
///   其余情况返回 `None`（作为参考展示/uncertain，避免误停用新发布模型）。
fn evaluate_model_degradation(
    target_model: &str,
    detected_model_id: &str,
    detected_display_name: &str,
    target_in_bank: bool,
) -> Option<bool> {
    if target_in_bank {
        return Some(is_model_degraded(
            target_model,
            detected_model_id,
            detected_display_name,
        ));
    }
    let target = proxy_service::normalize_model_for_fingerprint(target_model);
    let id = proxy_service::normalize_model_for_fingerprint(detected_model_id);
    let display = detected_display_name.trim().to_ascii_lowercase();
    if !is_lower_tier_model_tag(&target, &target) && is_lower_tier_model_tag(&id, &display) {
        Some(true)
    } else {
        None
    }
}

fn is_verdict_confident(top: &ModelScore, runner_up: Option<&ModelScore>) -> bool {
    let margin = runner_up.map(|r| top.score - r.score);
    if let Some(prob) = top.probability {
        prob >= DEGRADED_MIN_CONFIDENCE
            && margin.is_none_or(|m| m >= DEGRADED_MIN_MARGIN_CALIBRATED)
    } else {
        margin.is_some_and(|m| m >= DEGRADED_MIN_MARGIN_UNCALIBRATED)
    }
}

fn is_normal_verdict_uncertain(
    target_model: &str,
    top: &ModelScore,
    runner_up: Option<&ModelScore>,
    mixed_routing: bool,
) -> bool {
    if mixed_routing {
        return true;
    }
    if top
        .probability
        .is_some_and(|prob| prob < NORMAL_MIN_CONFIDENCE)
    {
        return true;
    }
    if let Some(ru) = runner_up {
        let margin = top.score - ru.score;
        if is_model_degraded(target_model, &ru.model, &ru.display_name)
            && margin < NORMAL_MIN_MARGIN_VS_DEGRADED
        {
            return true;
        }
    }
    false
}

/// 纯本地单样本一致性检查：对每个有效样本单独打分，识别“部分样本正常、部分样本明显降智”的 A/B 混合路由。
fn detect_mixed_sample_routing(
    target_model: &str,
    outputs: &[OutputSample],
    target_in_bank: bool,
) -> bool {
    let Ok(det) = detector() else {
        return false;
    };
    let mut accepted = Vec::new();
    for output in outputs {
        let mut nums = parse_numbers(&output.text);
        let minimum = minimum_numbers_for_expected(output.expected_count);
        if nums.len() >= minimum {
            if output.expected_count > 0 && nums.len() > output.expected_count {
                nums.truncate(output.expected_count);
            }
            accepted.push(nums);
        }
    }
    if accepted.len() < 2 {
        return false;
    }

    let mut strong_degraded_samples = 0usize;
    let mut normal_samples = 0usize;
    for seq in &accepted {
        if !sequence_model_like(std::slice::from_ref(seq)) {
            continue;
        }
        let Ok(ranking) = rank_shared_numbers(std::slice::from_ref(seq), &det.ranker) else {
            continue;
        };
        if ranking.len() < 2 {
            continue;
        }
        let mut best_idx = 0usize;
        let mut second_idx = 1usize;
        if ranking[second_idx] > ranking[best_idx] {
            std::mem::swap(&mut best_idx, &mut second_idx);
        }
        for i in 2..ranking.len() {
            if ranking[i] > ranking[best_idx] {
                second_idx = best_idx;
                best_idx = i;
            } else if ranking[i] > ranking[second_idx] {
                second_idx = i;
            }
        }
        let top_meta = &det.models[best_idx];
        let top_score = ranking[best_idx];
        let margin = top_score - ranking[second_idx];
        match evaluate_model_degradation(
            target_model,
            &top_meta.id,
            &top_meta.display_name,
            target_in_bank,
        ) {
            Some(true) => {
                let id_norm = proxy_service::normalize_model_for_fingerprint(&top_meta.id);
                let disp_lower = top_meta.display_name.to_ascii_lowercase();
                let is_low_tier = is_lower_tier_model_tag(&id_norm, &disp_lower);
                let strong = if is_low_tier {
                    top_score >= MIXED_SAMPLE_LOW_TIER_MIN_SCORE
                        && margin >= MIXED_SAMPLE_LOW_TIER_MIN_MARGIN
                } else {
                    top_score >= MIXED_SAMPLE_MIN_SCORE && margin >= MIXED_SAMPLE_MIN_MARGIN
                };
                if strong {
                    strong_degraded_samples += 1;
                }
            }
            Some(false) => {
                normal_samples += 1;
            }
            None => {}
        }
    }

    strong_degraded_samples >= 1 && normal_samples >= 1
}

pub(crate) fn is_fallback_model(detected_model_id: &str, fallback_models: &[String]) -> bool {
    if fallback_models.is_empty() {
        return false;
    }
    let detected = proxy_service::normalize_model_for_fingerprint(detected_model_id);
    if detected.is_empty() {
        return false;
    }
    fallback_models.iter().any(|candidate| {
        let normalized = proxy_service::normalize_model_for_fingerprint(candidate);
        !normalized.is_empty()
            && (normalized == detected
                || ((normalized == "gpt-6.1-sol" || normalized == "gpt-6-astra")
                    && (detected == "gpt-6.1-sol" || detected == "gpt-6-astra")))
    })
}

struct SimpleRng(u64);

impl SimpleRng {
    fn from_entropy() -> Self {
        let raw = Uuid::new_v4().as_u128();
        let seed = ((raw as u64) ^ ((raw >> 64) as u64)) | 1;
        Self(seed)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 as usize) % bound
    }
}

fn generate_challenges(count: usize) -> Vec<ChallengeSpec> {
    let mut rng = SimpleRng::from_entropy();
    let mut lengths: Vec<usize> = (292..=332).collect();
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len_idx = rng.next_usize(lengths.len());
        let expected_count = lengths.swap_remove(len_idx);
        let lang = &LANGUAGES[rng.next_usize(LANGUAGES.len())];
        let opening = lang.openings[rng.next_usize(lang.openings.len())];
        let action = lang.actions[rng.next_usize(lang.actions.len())];
        let request = format!(
            "{}{}{}{}{}",
            lang.request_prefix, action, lang.request_middle, expected_count, lang.request_suffix
        );
        let ending = lang.endings[rng.next_usize(lang.endings.len())];
        let separator = lang.separators[rng.next_usize(lang.separators.len())];
        let parts = [
            opening,
            request.as_str(),
            lang.rules,
            ending,
            separator,
            lang.start,
        ];
        out.push(ChallengeSpec {
            expected_count,
            prompt: parts.join(lang.space),
        });
    }
    out
}

fn extract_completed_text(value: &Value) -> String {
    let mut buf = String::new();
    let Some(items) = value
        .get("response")
        .and_then(|r| r.get("output"))
        .and_then(Value::as_array)
    else {
        return buf;
    };
    for item in items {
        let Some(contents) = item.get("content").and_then(Value::as_array) else {
            continue;
        };
        for c in contents {
            if let Some(t) = c.get("text").and_then(Value::as_str) {
                buf.push_str(t);
            }
        }
    }
    buf
}

fn is_transient_upstream_message(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("usage_limit")
        || lower.contains("insufficient_quota")
        || lower.contains("invalid_api_key")
        || lower.contains("account_deactivated")
    {
        return false;
    }
    lower.contains("server_is_overloaded")
        || lower.contains("overloaded")
        || lower.contains("rate_limit")
        || lower.contains("too_many_requests")
        || lower.contains("internal_server_error")
        || lower.contains("temporarily_unavailable")
}

fn format_upstream_error(context: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("usage_limit_reached") || lower.contains("usage_limit") {
        return "该账号额度已耗尽 (usage_limit_reached)，无法发起指纹采样".to_string();
    }
    format!("{context}: {}", truncate_for_error(raw.trim(), 220))
}

fn extract_sse_response_model(val: &Value) -> Option<String> {
    val.get("response")
        .and_then(|r| r.get("model"))
        .or_else(|| val.get("model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(ToString::to_string)
}

fn merge_model_probe(
    prev: Option<&ModelFingerprintProbe>,
    next: Option<&ModelFingerprintProbe>,
) -> Option<ModelFingerprintProbe> {
    match (prev, next) {
        (_, Some(n)) if n.skipped || n.error.is_none() || !n.detected_model.is_empty() => {
            Some(n.clone())
        }
        (Some(p), Some(n)) if !p.detected_model.is_empty() => Some(ModelFingerprintProbe {
            error: n.error.clone(),
            ..p.clone()
        }),
        (Some(p), None) => Some(p.clone()),
        (_, n) => n.cloned(),
    }
}

fn merge_fingerprint_summary_with_mode(
    prev: Option<&AccountFingerprintSummary>,
    next: &AccountFingerprintSummary,
    preserve_untouched_models: bool,
) -> AccountFingerprintSummary {
    let Some(previous) = prev else {
        return next.clone();
    };
    let prev_probes = previous.resolved_probes();
    let next_probes = next.resolved_probes();

    let merged_probes: Vec<ModelFingerprintProbe> = if preserve_untouched_models && !prev_probes.is_empty()
    {
        let mut out = Vec::with_capacity(prev_probes.len().max(next_probes.len()));
        let mut matched_next_indices = HashSet::new();
        for prev_probe in &prev_probes {
            if let Some((idx, next_match)) = next_probes
                .iter()
                .enumerate()
                .find(|(_, p)| p.target_model.eq_ignore_ascii_case(&prev_probe.target_model))
            {
                matched_next_indices.insert(idx);
                if let Some(merged) = merge_model_probe(Some(prev_probe), Some(next_match)) {
                    out.push(merged);
                }
            } else {
                out.push((*prev_probe).clone());
            }
        }
        for (idx, next_probe) in next_probes.iter().enumerate() {
            if !matched_next_indices.contains(&idx) {
                out.push((*next_probe).clone());
            }
        }
        out
    } else {
        next_probes
            .iter()
            .filter_map(|next_probe| {
                let prev_match = prev_probes
                    .iter()
                    .copied()
                    .find(|p| p.target_model.eq_ignore_ascii_case(&next_probe.target_model));
                merge_model_probe(prev_match, Some(next_probe))
            })
            .collect()
    };

    if next.error.is_some() && next.detected_model.is_empty() && !previous.detected_model.is_empty()
    {
        let merged_preserved_detection = merged_probes
            .iter()
            .any(|probe| !probe.detected_model.is_empty());
        if merged_preserved_detection {
            let mut composed = compose_account_summary(merged_probes);
            composed.checked_at = previous.checked_at;
            composed.error = next.error.clone();
            composed.auto_disabled_by_fingerprint = previous.auto_disabled_by_fingerprint;
            composed.auto_disabled_at = previous.auto_disabled_at;
            composed.recovery_attempts = previous.recovery_attempts;
            composed.next_recovery_at = previous.next_recovery_at;
            composed.last_recovery_attempt_at = previous.last_recovery_attempt_at;
            composed.disabled_window_reset_at = previous.disabled_window_reset_at;
            composed.last_reenabled_at = previous.last_reenabled_at;
            return composed;
        }
        return AccountFingerprintSummary {
            error: next.error.clone(),
            ..previous.clone()
        };
    }

    if merged_probes.is_empty() {
        return next.clone();
    }

    let mut composed = compose_account_summary(merged_probes);
    composed.checked_at = next.checked_at;
    composed.auto_disabled_by_fingerprint = next.auto_disabled_by_fingerprint;
    composed.auto_disabled_at = next.auto_disabled_at;
    composed.recovery_attempts = next.recovery_attempts;
    composed.next_recovery_at = next.next_recovery_at;
    composed.last_recovery_attempt_at = next
        .last_recovery_attempt_at
        .or(previous.last_recovery_attempt_at);
    composed.disabled_window_reset_at = next
        .disabled_window_reset_at
        .or(previous.disabled_window_reset_at);
    composed.last_reenabled_at = next.last_reenabled_at.or(previous.last_reenabled_at);
    composed
}

fn merge_fingerprint_summary(
    prev: Option<&AccountFingerprintSummary>,
    next: &AccountFingerprintSummary,
) -> AccountFingerprintSummary {
    merge_fingerprint_summary_with_mode(prev, next, false)
}

/// 当用户修改 `fingerprint_fallback_models` 后，立即对已缓存的指纹摘要重算 `fallback_matched` 与停用状态，
/// 无需重新消耗额度探测。返回需要清理运行时隔离或状态变更的账号 key 列表。
pub(crate) fn reconcile_fingerprints_with_fallback_models(store: &mut AccountsStore) -> Vec<String> {
    let fallback_models =
        normalize_fingerprint_fallback_models(store.settings.fingerprint_fallback_models.clone());
    sync_runtime_fallback_models(&fallback_models);

    let now = now_unix_seconds();
    let mut changed_keys = Vec::new();
    let mut enable_keys = Vec::new();
    let mut disable_keys = Vec::new();

    for (account_key, summary) in &mut store.settings.account_fingerprints {
        let prev_blocking = summary.has_blocking_degradation();
        let prev_fallback_only = summary.degraded && summary.fallback_matched;

        let mut probes: Vec<ModelFingerprintProbe> = summary
            .resolved_probes()
            .into_iter()
            .cloned()
            .collect();
        if !probes.is_empty() {
            for probe in &mut probes {
                probe.fallback_matched = probe.degraded
                    && !probe.skipped
                    && is_fallback_model(&probe.detected_model_id, &fallback_models);
            }
            let recomposed = compose_account_summary(probes);
            summary.degraded = recomposed.degraded;
            summary.uncertain = recomposed.uncertain;
            summary.fallback_matched = recomposed.fallback_matched;
            summary.detected_model = recomposed.detected_model;
            summary.detected_model_id = recomposed.detected_model_id;
            summary.confidence = recomposed.confidence;
            summary.score = recomposed.score;
            summary.runner_up_model = recomposed.runner_up_model;
            summary.runner_up_score = recomposed.runner_up_score;
            summary.probes = recomposed.probes;
            summary.sol = None;
            summary.astra = None;
        } else {
            summary.fallback_matched = summary.degraded
                && is_fallback_model(&summary.detected_model_id, &fallback_models);
        }

        let next_blocking = summary.has_blocking_degradation();
        if summary.auto_disabled_by_fingerprint && !next_blocking {
            clear_recovery_schedule(summary);
            enable_keys.push(account_key.clone());
            changed_keys.push(account_key.clone());
        } else if !prev_blocking && prev_fallback_only && next_blocking {
            summary.auto_disabled_by_fingerprint = true;
            summary.auto_disabled_at = Some(now);
            summary.recovery_attempts = 0;
            disable_keys.push(account_key.clone());
            changed_keys.push(account_key.clone());
        }
    }

    for account_key in &enable_keys {
        for account in &mut store.accounts {
            if account.account_key() == *account_key {
                account.api_proxy_enabled = true;
                account.updated_at = now;
            }
        }
        clear_account_runtime_quarantine(account_key);
    }

    for account_key in &disable_keys {
        let rep_usage = store
            .accounts
            .iter()
            .filter(|a| a.account_key() == *account_key)
            .find_map(|a| a.usage.clone());
        for account in &mut store.accounts {
            if account.account_key() == *account_key {
                account.api_proxy_enabled = false;
                account.updated_at = now;
            }
        }
        if let Some(summary) = store.settings.account_fingerprints.get_mut(account_key) {
            summary.next_recovery_at = Some(compute_next_recovery_at(now, 0, rep_usage.as_ref()));
        }
    }

    changed_keys
}

struct SampleAttemptResult {
    text: String,
    ttft_ms: Option<u64>,
    auth_json: Value,
    response_model: Option<String>,
    hard_mismatch: bool,
    invalid_reason: Option<String>,
}

async fn run_single_sample(
    app: &AppHandle,
    state: &AppState,
    account_key: &str,
    mut auth_json: Value,
    client: &reqwest::Client,
    target_model: &str,
    challenge: &ChallengeSpec,
) -> Result<SampleAttemptResult, String> {
    let url = format!(
        "{}/responses",
        crate::proxy_service::resolve_codex_upstream_base_url().trim_end_matches('/')
    );
    let body = serde_json::to_vec(&json!({
        "model": target_model,
        "instructions": "",
        "input": [{ "role": "user", "content": challenge.prompt }],
        "reasoning": { "effort": PROBE_REASONING_EFFORT },
        "store": false,
        "stream": true
    }))
    .map_err(|e| format!("序列化指纹探测请求失败: {e}"))?;

    let (client_version, client_user_agent) = proxy_service::codex_client_identity_pair();
    let installation_id = proxy_service::account_scoped_installation_id(account_key);
    let mut refreshed_on_401 = false;

    for attempt in 1..=PROBE_MAX_ATTEMPTS {
        let auth = auth::extract_auth(&auth_json)?;
        let started = Instant::now();
        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", auth.access_token))
            .header("ChatGPT-Account-Id", auth.account_id)
            .header("Accept", "text/event-stream")
            .header("Content-Type", "application/json")
            .header("User-Agent", &client_user_agent)
            .header("Originator", "codex_cli_rs")
            .header("Version", &client_version)
            .header("session-id", Uuid::new_v4().to_string())
            .header("x-client-request-id", Uuid::new_v4().to_string())
            .header("x-codex-installation-id", &installation_id)
            .body(body.clone())
            .send()
            .await;

        let response = match response {
            Ok(resp) => resp,
            Err(err) => {
                if attempt < PROBE_MAX_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(1500 * attempt as u64)).await;
                    continue;
                }
                return Err(format!("指纹探测请求失败: {err}"));
            }
        };

        let status = response.status();
        if status.as_u16() == 401 && !refreshed_on_401 {
            refreshed_on_401 = true;
            if let Ok(refreshed) = account_service::refresh_account_auth_with_operation_guard(
                app,
                state,
                account_key,
                &auth_json,
            )
            .await
            {
                auth_json = refreshed.auth_json;
                continue;
            }
        }

        if !status.is_success() {
            let err_bytes = response.bytes().await.unwrap_or_default();
            let err_text = String::from_utf8_lossy(&err_bytes);
            if (status.as_u16() == 429 || status.is_server_error())
                && attempt < PROBE_MAX_ATTEMPTS
                && !err_text.to_ascii_lowercase().contains("usage_limit")
            {
                tokio::time::sleep(Duration::from_millis(1500 * attempt as u64)).await;
                continue;
            }
            return Err(format_upstream_error(
                &format!("上游拒绝 HTTP {}", status.as_u16()),
                &err_text,
            ));
        }

        let mut decoder = proxy_service::SseDecoder::default();
        let mut stream = response.bytes_stream();
        let mut total_bytes = 0usize;
        let mut text = String::new();
        let mut ttft_ms = None;
        let mut response_model: Option<String> = None;
        let mut hard_mismatch = false;
        let mut invalid_reason: Option<String> = None;
        let mut saw_text_delta = false;
        let mut retryable_overload = None;
        let mut terminal_error = None;
        let mut finished = false;

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(err) => {
                    if !saw_text_delta && attempt < PROBE_MAX_ATTEMPTS {
                        retryable_overload = Some(format!("流式读取中断: {err}"));
                    } else if parse_numbers(&text).is_empty() {
                        terminal_error = Some(format!("读取流式响应失败: {err}"));
                    }
                    break;
                }
            };
            total_bytes = total_bytes.saturating_add(chunk.len());
            if total_bytes > MAX_PROBE_RESPONSE_BYTES {
                break;
            }
            for event in decoder.push(&chunk) {
                if event.data.trim() == "[DONE]" {
                    finished = true;
                    break;
                }
                let Ok(val) = serde_json::from_str::<Value>(&event.data) else {
                    continue;
                };
                if let Some(rm) = extract_sse_response_model(&val) {
                    if proxy_service::is_upstream_response_model_degraded(target_model, &rm) {
                        response_model = Some(rm);
                        hard_mismatch = true;
                        finished = true;
                        break;
                    }
                    response_model = Some(rm);
                }
                let kind = val.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "response.output_text.delta" => {
                        if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                            if !delta.is_empty() {
                                if !saw_text_delta {
                                    ttft_ms = Some(started.elapsed().as_millis() as u64);
                                    saw_text_delta = true;
                                }
                                text.push_str(delta);
                            }
                        }
                    }
                    "response.output_text.done" => {
                        if text.is_empty() {
                            if let Some(full) = val.get("text").and_then(Value::as_str) {
                                text.push_str(full);
                            }
                        }
                    }
                    "response.refusal.delta" | "response.refusal.done" => {
                        invalid_reason = Some("模型拒绝回答指纹采样提示".to_string());
                        finished = true;
                    }
                    "response.incomplete" => {
                        let reason = val
                            .pointer("/response/incomplete_details/reason")
                            .and_then(Value::as_str)
                            .unwrap_or("incomplete");
                        invalid_reason = Some(format!("采样响应未正常完成 ({reason})"));
                        finished = true;
                    }
                    "response.completed" | "response.done" => {
                        if text.is_empty() {
                            text = extract_completed_text(&val);
                        }
                        finished = true;
                    }
                    "response.failed" | "error" => {
                        let raw_err = val.to_string();
                        let msg = truncate_for_error(&raw_err, 240);
                        if !saw_text_delta
                            && attempt < PROBE_MAX_ATTEMPTS
                            && is_transient_upstream_message(&raw_err)
                        {
                            retryable_overload = Some(msg);
                        } else {
                            terminal_error = Some(format_upstream_error("模型返回失败", &raw_err));
                        }
                        finished = true;
                    }
                    _ => {}
                }

                if finished {
                    break;
                }

                if parse_numbers(&text).len() >= challenge.expected_count
                    && text.as_bytes().last().is_some_and(|b| !b.is_ascii_digit())
                {
                    finished = true;
                    break;
                }
            }
            if finished || retryable_overload.is_some() || terminal_error.is_some() {
                break;
            }
        }

        if let Some(_reason) = retryable_overload {
            tokio::time::sleep(Duration::from_millis(1500 * attempt as u64)).await;
            continue;
        }
        if let Some(err) = terminal_error {
            return Err(err);
        }

        if !finished {
            for event in decoder.finish() {
                if let Ok(val) = serde_json::from_str::<Value>(&event.data) {
                    if let Some(rm) = extract_sse_response_model(&val) {
                        if proxy_service::is_upstream_response_model_degraded(target_model, &rm) {
                            response_model = Some(rm);
                            hard_mismatch = true;
                        } else if response_model.is_none() {
                            response_model = Some(rm);
                        }
                    }
                    if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                        text.push_str(delta);
                    }
                }
            }
        }

        return Ok(SampleAttemptResult {
            text,
            ttft_ms,
            auth_json,
            response_model,
            hard_mismatch,
            invalid_reason,
        });
    }

    Err("指纹探测重试次数已耗尽".to_string())
}

/// 借鉴 Ikaleio/dubias `63661b9`：对单次“软失败”样本（拒答、未完成、有效数字不足）自动间隔 1s 重试 1 次。
async fn run_single_sample_with_invalid_retry(
    app: &AppHandle,
    state: &AppState,
    account_key: &str,
    mut auth_json: Value,
    client: &reqwest::Client,
    target_model: &str,
    challenge: &ChallengeSpec,
) -> Result<SampleAttemptResult, String> {
    let minimum = minimum_numbers_for_expected(challenge.expected_count);
    let mut last_sample: Option<SampleAttemptResult> = None;

    for retry in 0..=PROBE_INVALID_SAMPLE_RETRIES {
        let sample = run_single_sample(
            app,
            state,
            account_key,
            auth_json.clone(),
            client,
            target_model,
            challenge,
        )
        .await?;
        auth_json = sample.auth_json.clone();
        if sample.hard_mismatch {
            return Ok(sample);
        }
        let valid_count = parse_numbers(&sample.text).len();
        if valid_count >= minimum && sample.invalid_reason.is_none() {
            return Ok(sample);
        }
        last_sample = Some(sample);
        if retry < PROBE_INVALID_SAMPLE_RETRIES {
            tokio::time::sleep(Duration::from_millis(PROBE_INVALID_SAMPLE_RETRY_DELAY_MS)).await;
        }
    }

    Ok(last_sample.expect("at least one sample attempt ran"))
}

fn emit_progress(app: &AppHandle, event: AccountFingerprintProgressEvent) {
    let _ = app.emit(ACCOUNT_FINGERPRINT_PROGRESS_EVENT, event);
}

fn is_fatal_account_probe_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("usage_limit")
        || err.contains("额度已耗尽")
        || err.contains("HTTP 401")
        || err.contains("HTTP 403")
}

fn error_model_probe(
    target_model: &str,
    valid_samples: usize,
    total_samples: usize,
    ttft_ms: Option<u64>,
    err: String,
) -> ModelFingerprintProbe {
    ModelFingerprintProbe {
        target_model: target_model.to_string(),
        effort: PROBE_REASONING_EFFORT.to_string(),
        degraded: false,
        uncertain: false,
        fallback_matched: false,
        skipped: false,
        detected_model: String::new(),
        detected_model_id: String::new(),
        confidence: None,
        score: None,
        runner_up_model: None,
        runner_up_score: None,
        margin: None,
        upstream_response_model: None,
        hard_mismatch: false,
        mixed_routing: false,
        valid_samples,
        total_samples,
        ttft_ms,
        error: Some(err),
    }
}

fn skipped_model_probe(target_model: &str) -> ModelFingerprintProbe {
    ModelFingerprintProbe {
        target_model: target_model.to_string(),
        effort: PROBE_REASONING_EFFORT.to_string(),
        degraded: false,
        uncertain: false,
        fallback_matched: false,
        skipped: true,
        detected_model: String::new(),
        detected_model_id: String::new(),
        confidence: None,
        score: None,
        runner_up_model: None,
        runner_up_score: None,
        margin: None,
        upstream_response_model: None,
        hard_mismatch: false,
        mixed_routing: false,
        valid_samples: 0,
        total_samples: 0,
        ttft_ms: None,
        error: None,
    }
}

fn hard_mismatch_model_probe(
    target_model: &str,
    response_model: &str,
    fallback_models: &[String],
    total_samples: usize,
    ttft_ms: Option<u64>,
) -> ModelFingerprintProbe {
    let normalized = proxy_service::normalize_model_for_fingerprint(response_model);
    let detected_id = if normalized.is_empty() {
        response_model.trim().to_ascii_lowercase()
    } else {
        normalized
    };
    let fallback_matched = is_fallback_model(&detected_id, fallback_models);
    ModelFingerprintProbe {
        target_model: target_model.to_string(),
        effort: PROBE_REASONING_EFFORT.to_string(),
        degraded: true,
        uncertain: false,
        fallback_matched,
        skipped: false,
        detected_model: response_model.trim().to_string(),
        detected_model_id: detected_id,
        confidence: Some(1.0),
        score: None,
        runner_up_model: None,
        runner_up_score: None,
        margin: None,
        upstream_response_model: Some(response_model.trim().to_string()),
        hard_mismatch: true,
        mixed_routing: false,
        valid_samples: 0,
        total_samples: total_samples.max(1),
        ttft_ms,
        error: None,
    }
}

fn should_early_accept_two_samples_for_target(
    target_model: &str,
    outputs: &[OutputSample],
) -> bool {
    if outputs.len() != FAST_PATH_MIN_SAMPLES {
        return false;
    }
    if outputs.iter().any(|sample| sample.text.trim().is_empty()) {
        return false;
    }
    let Ok(det) = detector() else {
        return false;
    };
    let target_in_bank = is_model_in_detector_bank(target_model, &det.models);
    if !target_in_bank {
        return false;
    }
    let Ok(analysis) = analyze_outputs(outputs, true) else {
        return false;
    };
    if analysis.used_outputs != FAST_PATH_MIN_SAMPLES || analysis.results.len() < 2 {
        return false;
    }
    if detect_mixed_sample_routing(target_model, outputs, target_in_bank) {
        return false;
    }
    let top = &analysis.results[0];
    let runner_up = &analysis.results[1];
    if top.score < FAST_PATH_MIN_SCORE || (top.score - runner_up.score) < FAST_PATH_MIN_MARGIN {
        return false;
    }
    let raw_degraded = is_model_degraded(target_model, &top.model, &top.display_name);
    if !raw_degraded {
        return true;
    }
    // 准备判降智时，仅在命中明确低配族（luna/5.x/4o/mini/nano）时允许 2 样本早停；
    // 同代相近版本（如 6.3 -> 6.2）至少采满 3 样本获取校准概率，避免无置信度误停用。
    let top_id = proxy_service::normalize_model_for_fingerprint(&top.model);
    let top_disp = top.display_name.to_ascii_lowercase();
    is_lower_tier_model_tag(&top_id, &top_disp)
}

#[cfg(test)]
fn should_early_accept_two_samples(outputs: &[OutputSample]) -> bool {
    should_early_accept_two_samples_for_target("gpt-6.1-sol", outputs)
}

async fn probe_single_model_for_account(
    app: &AppHandle,
    state: &AppState,
    account_key: &str,
    mut auth_json: Value,
    client: &reqwest::Client,
    target_model: &str,
    fallback_models: &[String],
    short_label: &str,
    progress_offset: usize,
    total_samples: usize,
    trigger: Option<&str>,
    serialize_samples: bool,
) -> (ModelFingerprintProbe, Value, Option<String>) {
    let max_samples = PROBE_SAMPLE_COUNT + PROBE_EXTRA_SAMPLE_COUNT;
    let challenges = generate_challenges(max_samples);
    let mut outputs = Vec::with_capacity(max_samples);
    let mut ttfts = Vec::with_capacity(max_samples);
    let mut last_error: Option<String> = None;
    let mut fatal_error: Option<String> = None;
    let mut observed_response_model: Option<String> = None;
    let mut hard_mismatch_model: Option<String> = None;

    let (res0, res1) = if serialize_samples {
        // 防风控克制模式下逐条错峰采样，避免同账号瞬间并发发出两条高度相似的随机整数提示词。
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key: account_key.to_string(),
                status: "probing".to_string(),
                completed_samples: progress_offset,
                total_samples,
                message: Some(format!("{short_label} 采样 1/{PROBE_SAMPLE_COUNT}")),
                summary: None,
                api_proxy_enabled: None,
                trigger: trigger.map(str::to_string),
            },
        );
        let r0 = run_single_sample_with_invalid_retry(
            app,
            state,
            account_key,
            auth_json.clone(),
            client,
            target_model,
            &challenges[0],
        )
        .await;
        if let Ok(ref sample) = r0 {
            auth_json = sample.auth_json.clone();
            if sample.hard_mismatch {
                if let Some(rm) = sample.response_model.as_deref() {
                    return (
                        hard_mismatch_model_probe(
                            target_model,
                            rm,
                            fallback_models,
                            1,
                            sample.ttft_ms,
                        ),
                        auth_json,
                        None,
                    );
                }
            }
        }
        if let Err(ref err) = r0 {
            if is_fatal_account_probe_error(err) {
                return (
                    error_model_probe(target_model, 0, 1, None, err.clone()),
                    auth_json,
                    Some(err.clone()),
                );
            }
        }
        let jitter = (Uuid::new_v4().as_bytes()[0] as u64) % (PROBE_SAMPLE_STAGGER_SPAN_MS + 1);
        tokio::time::sleep(Duration::from_millis(PROBE_SAMPLE_STAGGER_MIN_MS + jitter)).await;
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key: account_key.to_string(),
                status: "probing".to_string(),
                completed_samples: progress_offset + 1,
                total_samples,
                message: Some(format!("{short_label} 采样 2/{PROBE_SAMPLE_COUNT}")),
                summary: None,
                api_proxy_enabled: None,
                trigger: trigger.map(str::to_string),
            },
        );
        let r1 = run_single_sample_with_invalid_retry(
            app,
            state,
            account_key,
            auth_json.clone(),
            client,
            target_model,
            &challenges[1],
        )
        .await;
        (r0, r1)
    } else {
        // 单号交互式检测或同步哨兵复检：前 2 个样本并发探测，首轮耗时减半。
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key: account_key.to_string(),
                status: "probing".to_string(),
                completed_samples: progress_offset,
                total_samples,
                message: Some(format!("{short_label} 并发采样 1-2/{PROBE_SAMPLE_COUNT}")),
                summary: None,
                api_proxy_enabled: None,
                trigger: trigger.map(str::to_string),
            },
        );
        tokio::join!(
            run_single_sample_with_invalid_retry(
                app,
                state,
                account_key,
                auth_json.clone(),
                client,
                target_model,
                &challenges[0],
            ),
            run_single_sample_with_invalid_retry(
                app,
                state,
                account_key,
                auth_json.clone(),
                client,
                target_model,
                &challenges[1],
            ),
        )
    };

    for (idx, res) in [(0usize, res0), (1usize, res1)] {
        match res {
            Ok(sample) => {
                auth_json = sample.auth_json;
                if let Some(t) = sample.ttft_ms {
                    ttfts.push(t);
                }
                if let Some(rm) = sample.response_model {
                    if sample.hard_mismatch && hard_mismatch_model.is_none() {
                        hard_mismatch_model = Some(rm.clone());
                    }
                    observed_response_model = Some(rm);
                }
                if let Some(reason) = sample.invalid_reason {
                    last_error = Some(reason);
                }
                outputs.push(OutputSample {
                    text: sample.text,
                    expected_count: challenges[idx].expected_count,
                });
            }
            Err(err) => {
                if is_fatal_account_probe_error(&err) && fatal_error.is_none() {
                    fatal_error = Some(err.clone());
                }
                last_error = Some(err);
                outputs.push(OutputSample {
                    text: String::new(),
                    expected_count: challenges[idx].expected_count,
                });
            }
        }
    }

    let avg_ttft_of = |vals: &[u64]| -> Option<u64> {
        if vals.is_empty() {
            None
        } else {
            Some(vals.iter().sum::<u64>() / vals.len() as u64)
        }
    };

    if let Some(fatal) = fatal_error.as_ref() {
        return (
            error_model_probe(target_model, 0, outputs.len(), avg_ttft_of(&ttfts), fatal.clone()),
            auth_json,
            fatal_error,
        );
    }

    if let Some(rm) = hard_mismatch_model.as_deref() {
        return (
            hard_mismatch_model_probe(
                target_model,
                rm,
                fallback_models,
                outputs.len(),
                avg_ttft_of(&ttfts),
            ),
            auth_json,
            None,
        );
    }

    let early_accepted = last_error.is_none()
        && should_early_accept_two_samples_for_target(target_model, &outputs);

    if !early_accepted {
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key: account_key.to_string(),
                status: "probing".to_string(),
                completed_samples: progress_offset + FAST_PATH_MIN_SAMPLES,
                total_samples,
                message: Some(format!(
                    "{short_label} 采样 {PROBE_SAMPLE_COUNT}/{PROBE_SAMPLE_COUNT}"
                )),
                summary: None,
                api_proxy_enabled: None,
                trigger: trigger.map(str::to_string),
            },
        );
        match run_single_sample_with_invalid_retry(
            app,
            state,
            account_key,
            auth_json.clone(),
            client,
            target_model,
            &challenges[2],
        )
        .await
        {
            Ok(sample) => {
                auth_json = sample.auth_json;
                if let Some(t) = sample.ttft_ms {
                    ttfts.push(t);
                }
                if let Some(rm) = sample.response_model {
                    if sample.hard_mismatch && hard_mismatch_model.is_none() {
                        hard_mismatch_model = Some(rm.clone());
                    }
                    observed_response_model = Some(rm);
                }
                if let Some(reason) = sample.invalid_reason {
                    last_error = Some(reason);
                }
                outputs.push(OutputSample {
                    text: sample.text,
                    expected_count: challenges[2].expected_count,
                });
            }
            Err(err) => {
                if is_fatal_account_probe_error(&err) {
                    fatal_error = Some(err.clone());
                }
                last_error = Some(err);
                outputs.push(OutputSample {
                    text: String::new(),
                    expected_count: challenges[2].expected_count,
                });
            }
        }
    }

    if let Some(fatal) = fatal_error.as_ref() {
        return (
            error_model_probe(target_model, 0, outputs.len(), avg_ttft_of(&ttfts), fatal.clone()),
            auth_json,
            fatal_error,
        );
    }

    if let Some(rm) = hard_mismatch_model.as_deref() {
        return (
            hard_mismatch_model_probe(
                target_model,
                rm,
                fallback_models,
                outputs.len(),
                avg_ttft_of(&ttfts),
            ),
            auth_json,
            None,
        );
    }

    let target_in_bank = detector()
        .map(|det| is_model_in_detector_bank(target_model, &det.models))
        .unwrap_or(true);

    if outputs.len() == PROBE_SAMPLE_COUNT {
        let mixed_initial = detect_mixed_sample_routing(target_model, &outputs, target_in_bank);
        let needs_extra = analyze_outputs(&outputs, true)
            .ok()
            .map(|analysis| {
                if analysis.used_outputs < PROBE_SAMPLE_COUNT {
                    return true;
                }
                let Some(top) = analysis.results.first() else {
                    return false;
                };
                let runner_up = analysis.results.get(1);
                match evaluate_model_degradation(
                    target_model,
                    &top.model,
                    &top.display_name,
                    target_in_bank,
                ) {
                    Some(true) => !is_verdict_confident(top, runner_up),
                    Some(false) => {
                        is_normal_verdict_uncertain(target_model, top, runner_up, mixed_initial)
                    }
                    None => false,
                }
            })
            .unwrap_or(false);
        if needs_extra {
            for (extra_idx, challenge) in challenges.iter().skip(PROBE_SAMPLE_COUNT).enumerate() {
                let current_num = PROBE_SAMPLE_COUNT + extra_idx + 1;
                emit_progress(
                    app,
                    AccountFingerprintProgressEvent {
                        account_key: account_key.to_string(),
                        status: "probing".to_string(),
                        completed_samples: progress_offset + current_num - 1,
                        total_samples: total_samples.max(progress_offset + max_samples),
                        message: Some(format!("{short_label} 补采 {current_num}/{max_samples}")),
                        summary: None,
                        api_proxy_enabled: None,
                        trigger: trigger.map(str::to_string),
                    },
                );
                match run_single_sample_with_invalid_retry(
                    app,
                    state,
                    account_key,
                    auth_json.clone(),
                    client,
                    target_model,
                    challenge,
                )
                .await
                {
                    Ok(sample) => {
                        auth_json = sample.auth_json;
                        if let Some(t) = sample.ttft_ms {
                            ttfts.push(t);
                        }
                        if let Some(rm) = sample.response_model {
                            if sample.hard_mismatch && hard_mismatch_model.is_none() {
                                hard_mismatch_model = Some(rm.clone());
                            }
                            observed_response_model = Some(rm);
                        }
                        if let Some(reason) = sample.invalid_reason {
                            last_error = Some(reason);
                        }
                        outputs.push(OutputSample {
                            text: sample.text,
                            expected_count: challenge.expected_count,
                        });
                        if hard_mismatch_model.is_some() {
                            break;
                        }
                        if let Ok(analysis) = analyze_outputs(&outputs, true) {
                            if analysis.used_outputs >= PROBE_SAMPLE_COUNT {
                                if let Some(top) = analysis.results.first() {
                                    let runner_up = analysis.results.get(1);
                                    let mixed_now = detect_mixed_sample_routing(
                                        target_model,
                                        &outputs,
                                        target_in_bank,
                                    );
                                    let settled = match evaluate_model_degradation(
                                        target_model,
                                        &top.model,
                                        &top.display_name,
                                        target_in_bank,
                                    ) {
                                        Some(true) => is_verdict_confident(top, runner_up),
                                        Some(false) => !is_normal_verdict_uncertain(
                                            target_model,
                                            top,
                                            runner_up,
                                            mixed_now,
                                        ),
                                        None => true,
                                    };
                                    if settled {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    Err(err) => {
                        if is_fatal_account_probe_error(&err) {
                            fatal_error = Some(err.clone());
                            last_error = Some(err);
                            break;
                        }
                        last_error = Some(err);
                        outputs.push(OutputSample {
                            text: String::new(),
                            expected_count: challenge.expected_count,
                        });
                    }
                }
            }
        }
    }

    let avg_ttft = avg_ttft_of(&ttfts);

    if let Some(fatal) = fatal_error.as_ref() {
        return (
            error_model_probe(target_model, 0, outputs.len(), avg_ttft, fatal.clone()),
            auth_json,
            fatal_error,
        );
    }

    if let Some(rm) = hard_mismatch_model.as_deref() {
        return (
            hard_mismatch_model_probe(target_model, rm, fallback_models, outputs.len(), avg_ttft),
            auth_json,
            None,
        );
    }

    let attempted_samples = outputs.len().max(1);
    let mixed_routing = detect_mixed_sample_routing(target_model, &outputs, target_in_bank);
    let probe = match analyze_outputs(&outputs, true) {
        Ok(analysis) if !analysis.results.is_empty() => {
            let top = &analysis.results[0];
            let runner_up = analysis.results.get(1);
            let margin = runner_up.map(|r| top.score - r.score);
            let confident = is_verdict_confident(top, runner_up);
            let (degraded, uncertain) = match evaluate_model_degradation(
                target_model,
                &top.model,
                &top.display_name,
                target_in_bank,
            ) {
                Some(true) => (confident, !confident),
                Some(false) => (
                    false,
                    is_normal_verdict_uncertain(target_model, top, runner_up, mixed_routing),
                ),
                None => (false, true),
            };
            let fallback_matched = degraded && is_fallback_model(&top.model, fallback_models);
            ModelFingerprintProbe {
                target_model: target_model.to_string(),
                effort: PROBE_REASONING_EFFORT.to_string(),
                degraded,
                uncertain,
                fallback_matched,
                skipped: false,
                detected_model: top.display_name.clone(),
                detected_model_id: top.model.clone(),
                confidence: top.probability,
                score: Some(top.score),
                runner_up_model: runner_up.map(|r| r.display_name.clone()),
                runner_up_score: runner_up.map(|r| r.score),
                margin,
                upstream_response_model: observed_response_model,
                hard_mismatch: false,
                mixed_routing,
                valid_samples: analysis.used_outputs,
                total_samples: attempted_samples,
                ttft_ms: avg_ttft,
                error: None,
            }
        }
        Ok(analysis) => error_model_probe(
            target_model,
            analysis.used_outputs,
            attempted_samples,
            avg_ttft,
            last_error.unwrap_or_else(|| {
                if analysis.decision == "not_model" {
                    "输出数字分布不符合语言模型特征，未完成指纹判定".to_string()
                } else {
                    "有效样本不足，未完成指纹判定".to_string()
                }
            }),
        ),
        Err(err) => error_model_probe(target_model, 0, attempted_samples, avg_ttft, err),
    };

    (probe, auth_json, None)
}

fn compose_account_summary(probes: Vec<ModelFingerprintProbe>) -> AccountFingerprintSummary {
    let degraded = probes.iter().any(|probe| !probe.skipped && probe.degraded);
    let has_blocking_degraded = probes
        .iter()
        .any(|probe| !probe.skipped && probe.degraded && !probe.fallback_matched);
    let uncertain = !degraded && probes.iter().any(|probe| !probe.skipped && probe.uncertain);
    let fallback_matched = degraded && !has_blocking_degraded;
    let primary = probes
        .iter()
        .find(|probe| {
            !probe.skipped
                && probe.degraded
                && !probe.fallback_matched
                && !probe.detected_model.is_empty()
        })
        .or_else(|| {
            probes
                .iter()
                .find(|probe| !probe.skipped && probe.degraded && !probe.detected_model.is_empty())
        })
        .or_else(|| {
            probes
                .iter()
                .find(|probe| !probe.skipped && probe.uncertain && !probe.detected_model.is_empty())
        })
        .or_else(|| {
            probes
                .iter()
                .find(|probe| !probe.skipped && !probe.detected_model.is_empty())
        })
        .or_else(|| probes.first());

    let mut seen_detected_ids = Vec::new();
    let mut detected_names = Vec::new();
    for probe in probes.iter().filter(|probe| !probe.skipped) {
        if probe.detected_model.is_empty() {
            continue;
        }
        let id_key = if probe.detected_model_id.is_empty() {
            probe.detected_model.to_ascii_lowercase()
        } else {
            probe.detected_model_id.to_ascii_lowercase()
        };
        if !seen_detected_ids.contains(&id_key) {
            seen_detected_ids.push(id_key);
            detected_names.push(probe.detected_model.clone());
        }
    }
    let detected_model = detected_names.join(" / ");

    let active_errors: Vec<(&ModelFingerprintProbe, &str)> = probes
        .iter()
        .filter(|probe| !probe.skipped)
        .filter_map(|probe| probe.error.as_deref().map(|err| (probe, err)))
        .collect();
    let error = if active_errors.is_empty() {
        None
    } else if probes.len() == 1
        || (active_errors.len() == probes.iter().filter(|probe| !probe.skipped).count()
            && active_errors
                .iter()
                .all(|(_, err)| *err == active_errors[0].1))
    {
        Some(active_errors[0].1.to_string())
    } else {
        Some(
            active_errors
                .iter()
                .map(|(probe, err)| format!("{}: {err}", short_model_tag(&probe.target_model)))
                .collect::<Vec<_>>()
                .join("; "),
        )
    };

    let ttfts: Vec<u64> = probes
        .iter()
        .filter(|probe| !probe.skipped)
        .filter_map(|probe| probe.ttft_ms)
        .collect();
    let ttft_ms = if ttfts.is_empty() {
        None
    } else {
        Some(ttfts.iter().sum::<u64>() / ttfts.len() as u64)
    };
    let valid_samples: usize = probes.iter().map(|probe| probe.valid_samples).sum();
    let total_samples: usize = probes.iter().map(|probe| probe.total_samples).sum();
    let target_models: Vec<String> = probes.iter().map(|probe| probe.target_model.clone()).collect();
    let target_model = format_target_models_label(&target_models);

    AccountFingerprintSummary {
        degraded,
        uncertain,
        fallback_matched,
        target_model,
        detected_model,
        detected_model_id: primary
            .map(|probe| probe.detected_model_id.clone())
            .unwrap_or_default(),
        confidence: primary.and_then(|probe| probe.confidence),
        score: primary.and_then(|probe| probe.score),
        runner_up_model: primary.and_then(|probe| probe.runner_up_model.clone()),
        runner_up_score: primary.and_then(|probe| probe.runner_up_score),
        valid_samples,
        total_samples,
        ttft_ms,
        checked_at: now_unix_seconds(),
        error,
        probes,
        sol: None,
        astra: None,
        auto_disabled_by_fingerprint: false,
        auto_disabled_at: None,
        recovery_attempts: 0,
        next_recovery_at: None,
        last_recovery_attempt_at: None,
        disabled_window_reset_at: None,
        last_reenabled_at: None,
    }
}

async fn probe_single_account(
    app: &AppHandle,
    state: &AppState,
    account: StoredAccount,
    target_models: &[String],
    fallback_models: &[String],
    client: &reqwest::Client,
    trigger: Option<&str>,
) -> (String, AccountFingerprintSummary) {
    probe_single_account_with_pacing(
        app,
        state,
        account,
        target_models,
        fallback_models,
        client,
        trigger,
        false,
    )
    .await
}

async fn probe_single_account_with_pacing(
    app: &AppHandle,
    state: &AppState,
    account: StoredAccount,
    target_models: &[String],
    fallback_models: &[String],
    client: &reqwest::Client,
    trigger: Option<&str>,
    serialize_samples: bool,
) -> (String, AccountFingerprintSummary) {
    let account_key = account.account_key();
    let effective_models = if target_models.is_empty() {
        default_fingerprint_probe_models()
    } else {
        target_models.to_vec()
    };
    let initial_total_samples = PROBE_SAMPLE_COUNT * effective_models.len();
    emit_progress(
        app,
        AccountFingerprintProgressEvent {
            account_key: account_key.clone(),
            status: "probing".to_string(),
            completed_samples: 0,
            total_samples: initial_total_samples,
            message: Some("准备授权...".to_string()),
            summary: None,
            api_proxy_enabled: Some(account.api_proxy_enabled),
            trigger: trigger.map(str::to_string),
        },
    );

    let mut auth_json = account_service::refresh_latest_auth_json_if_newer(
        app,
        state,
        &account_key,
        &account.auth_json,
    )
    .await;
    if auth::auth_tokens_need_refresh(&auth_json) {
        match account_service::refresh_account_auth_with_operation_guard(
            app,
            state,
            &account_key,
            &auth_json,
        )
        .await
        {
            Ok(refreshed) => auth_json = refreshed.auth_json,
            Err(failure) => {
                let err = failure
                    .refresh_error
                    .or(failure.auth_refresh_error)
                    .unwrap_or_else(|| "检测指纹前刷新授权失败".to_string());
                return (
                    account_key,
                    error_summary(&effective_models, 0, None, err),
                );
            }
        }
    }

    let mut probes = Vec::with_capacity(effective_models.len());
    let mut completed_samples = 0usize;
    let mut confirmed_blocking_degraded = false;
    let mut fatal_error: Option<String> = None;

    for (index, target_model) in effective_models.iter().enumerate() {
        if let Some(fatal_err) = fatal_error.as_ref() {
            probes.push(error_model_probe(target_model, 0, 0, None, fatal_err.clone()));
            continue;
        }
        if confirmed_blocking_degraded {
            // 前序模型已高置信度确认降智（且非兜底模型）时直接早停，跳过剩余模型以节省额度。
            probes.push(skipped_model_probe(target_model));
            continue;
        }
        let remaining_models = effective_models.len() - index;
        let short_label = short_model_tag(target_model);
        let (probe, updated_auth, fatal) = probe_single_model_for_account(
            app,
            state,
            &account_key,
            auth_json,
            client,
            target_model,
            fallback_models,
            &short_label,
            completed_samples,
            completed_samples + PROBE_SAMPLE_COUNT * remaining_models,
            trigger,
            serialize_samples,
        )
        .await;
        auth_json = updated_auth;
        completed_samples = completed_samples.saturating_add(probe.total_samples);
        if fatal.is_some() {
            fatal_error = fatal;
        } else if probe.degraded && !probe.fallback_matched && probe.error.is_none() {
            confirmed_blocking_degraded = true;
        }
        probes.push(probe);
    }

    (account_key, compose_account_summary(probes))
}

fn error_summary(
    target_models: &[String],
    valid_samples: usize,
    ttft_ms: Option<u64>,
    err: String,
) -> AccountFingerprintSummary {
    let effective_models = if target_models.is_empty() {
        default_fingerprint_probe_models()
    } else {
        target_models.to_vec()
    };
    let probes: Vec<ModelFingerprintProbe> = effective_models
        .iter()
        .map(|model| error_model_probe(model, 0, PROBE_SAMPLE_COUNT, ttft_ms, err.clone()))
        .collect();
    AccountFingerprintSummary {
        degraded: false,
        uncertain: false,
        fallback_matched: false,
        target_model: format_target_models_label(&effective_models),
        detected_model: String::new(),
        detected_model_id: String::new(),
        confidence: None,
        score: None,
        runner_up_model: None,
        runner_up_score: None,
        valid_samples,
        total_samples: PROBE_SAMPLE_COUNT * effective_models.len(),
        ttft_ms,
        checked_at: now_unix_seconds(),
        error: Some(err),
        probes,
        sol: None,
        astra: None,
        auto_disabled_by_fingerprint: false,
        auto_disabled_at: None,
        recovery_attempts: 0,
        next_recovery_at: None,
        last_recovery_attempt_at: None,
        disabled_window_reset_at: None,
        last_reenabled_at: None,
    }
}

fn account_has_blocking_auth_or_usage_issue(account: &StoredAccount) -> bool {
    account.auth_refresh_blocked
        || account.auth_refresh_error.is_some()
        || account.profile_integrity_error.is_some()
        || account.profile_last_validation_error.is_some()
        || account
            .usage_error
            .as_deref()
            .is_some_and(auto_switch::usage_error_is_authorization_failure)
}

fn quota_window_deferral(window: Option<&UsageWindow>, threshold: f64, now: i64) -> Option<i64> {
    let window = window?;
    if window.reset_at.is_some_and(|ts| ts <= now) {
        return None;
    }
    if !window.used_percent.is_finite() || window.used_percent < threshold {
        return None;
    }
    let reset_at = window.reset_at.filter(|&ts| ts > now);
    Some(
        reset_at
            .map(|ts| ts.saturating_add(RECOVERY_WINDOW_RESET_LEAD_SECS))
            .unwrap_or_else(|| now.saturating_add(RECOVERY_BACKOFF_SECS[0])),
    )
}

fn effective_background_probe_max_five_hour_used(min_remaining_percent: f64) -> f64 {
    let clamped = if min_remaining_percent.is_finite() {
        min_remaining_percent.clamp(0.0, 95.0)
    } else {
        0.0
    };
    let user_cap = (100.0 - clamped).max(5.0);
    RECOVERY_MAX_FIVE_HOUR_USED_PERCENT.min(user_cap)
}

fn quota_deferral_until_with_min_remaining(
    usage: Option<&UsageSnapshot>,
    now: i64,
    min_remaining_percent: f64,
) -> Option<i64> {
    let usage = usage?;
    let five_hour_cap = effective_background_probe_max_five_hour_used(min_remaining_percent);
    let five_hour = quota_window_deferral(usage.five_hour.as_ref(), five_hour_cap, now);
    let one_week = quota_window_deferral(
        usage.one_week.as_ref(),
        RECOVERY_MAX_ONE_WEEK_USED_PERCENT,
        now,
    );
    match (five_hour, one_week) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

fn quota_deferral_until(usage: Option<&UsageSnapshot>, now: i64) -> Option<i64> {
    quota_deferral_until_with_min_remaining(usage, now, 0.0)
}

fn window_reset_since(
    window: Option<&UsageWindow>,
    max_used_percent: f64,
    prev_checked_at: i64,
    now: i64,
) -> bool {
    let Some(window) = window else {
        return false;
    };
    let Some(reset_at) = window.reset_at else {
        return false;
    };
    if window.used_percent.is_finite() && window.used_percent >= max_used_percent {
        return false;
    }
    if prev_checked_at < reset_at && reset_at.saturating_add(RECOVERY_WINDOW_RESET_LEAD_SECS) <= now
    {
        return true;
    }
    if window.window_seconds > 0 {
        let window_started_at = reset_at.saturating_sub(window.window_seconds);
        if prev_checked_at < window_started_at && window_started_at <= now {
            return true;
        }
    }
    false
}

fn window_reset_allows_early_recovery(
    prev_checked_at: i64,
    usage: Option<&UsageSnapshot>,
    now: i64,
) -> bool {
    if now.saturating_sub(prev_checked_at) < RECOVERY_MIN_INTERVAL_SECS {
        return false;
    }
    let Some(usage) = usage else {
        return false;
    };
    if quota_deferral_until(Some(usage), now).is_some() {
        return false;
    }
    window_reset_since(
        usage.five_hour.as_ref(),
        RECOVERY_MAX_FIVE_HOUR_USED_PERCENT,
        prev_checked_at,
        now,
    ) || window_reset_since(
        usage.one_week.as_ref(),
        RECOVERY_MAX_ONE_WEEK_USED_PERCENT,
        prev_checked_at,
        now,
    )
}

fn compute_next_recovery_at_with_pacing(
    now: i64,
    attempts: u32,
    usage: Option<&UsageSnapshot>,
    conservative: bool,
    jitter_secs: i64,
) -> i64 {
    let table = if conservative {
        &RECOVERY_BACKOFF_CONSERVATIVE_SECS
    } else {
        &RECOVERY_BACKOFF_SECS
    };
    let idx = (attempts as usize).min(table.len() - 1);
    let mut next_at = now
        .saturating_add(table[idx])
        .saturating_add(jitter_secs.clamp(0, RECOVERY_JITTER_MAX_SECS));
    if let Some(defer_until) = quota_deferral_until(usage, now) {
        next_at = next_at.max(defer_until);
    } else if let Some(five_hour) = usage.and_then(|u| u.five_hour.as_ref()) {
        // 5h 窗口接近耗尽时避开临界探测，等窗口重置后再测以节省残余额度。
        if five_hour.used_percent.is_finite()
            && five_hour.used_percent >= RECOVERY_PRE_RESET_DEFER_FIVE_HOUR_PERCENT
        {
            if let Some(reset_at) = five_hour.reset_at.filter(|&ts| ts > now && ts <= next_at) {
                next_at = next_at.max(reset_at.saturating_add(RECOVERY_WINDOW_RESET_LEAD_SECS));
            }
        }
    }
    next_at
}

fn compute_next_recovery_at(now: i64, attempts: u32, usage: Option<&UsageSnapshot>) -> i64 {
    compute_next_recovery_at_with_pacing(now, attempts, usage, false, 0)
}

fn recovery_schedule_jitter_secs(conservative: bool) -> i64 {
    if !conservative {
        return 0;
    }
    let bytes = Uuid::new_v4();
    let raw = u16::from_le_bytes([bytes.as_bytes()[0], bytes.as_bytes()[1]]) as i64;
    raw % (RECOVERY_JITTER_MAX_SECS + 1)
}

fn capture_window_reset_at(usage: Option<&UsageSnapshot>) -> Option<i64> {
    let usage = usage?;
    usage
        .five_hour
        .as_ref()
        .and_then(|w| w.reset_at)
        .or_else(|| usage.one_week.as_ref().and_then(|w| w.reset_at))
}

fn is_idle_unactivated_five_hour_window(usage: Option<&UsageSnapshot>) -> bool {
    usage
        .and_then(|u| u.five_hour.as_ref())
        .is_some_and(|w| w.used_percent.is_finite() && w.used_percent <= 0.5)
}

fn compute_transient_recovery_retry_at(
    now: i64,
    error: Option<&str>,
    usage: Option<&UsageSnapshot>,
) -> i64 {
    let is_quota_exhausted = error.is_some_and(|raw| {
        let lower = raw.to_ascii_lowercase();
        lower.contains("usage_limit") || raw.contains("额度已耗尽")
    });
    let mut next_at = now.saturating_add(if is_quota_exhausted {
        RECOVERY_BACKOFF_SECS[0]
    } else {
        RECOVERY_TRANSIENT_RETRY_SECS
    });
    if let Some(defer_until) = quota_deferral_until(usage, now) {
        next_at = next_at.max(defer_until);
    } else if is_quota_exhausted {
        if let Some(reset_at) = usage
            .and_then(|u| u.five_hour.as_ref())
            .and_then(|w| w.reset_at)
            .filter(|&ts| ts > now)
        {
            next_at = next_at.max(reset_at.saturating_add(RECOVERY_WINDOW_RESET_LEAD_SECS));
        }
    }
    next_at
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryEligibility {
    Skip,
    DeferUntil(i64),
    Wait,
    Due,
}

fn recovery_probe_due_with_pacing_and_floor(
    account: &StoredAccount,
    summary: &AccountFingerprintSummary,
    now: i64,
    conservative: bool,
    min_remaining_percent: f64,
) -> RecoveryEligibility {
    if !matches!(account.source_kind, AccountSourceKind::Chatgpt)
        || account.api_proxy_enabled
        || !summary.auto_disabled_by_fingerprint
        || account_has_blocking_auth_or_usage_issue(account)
    {
        return RecoveryEligibility::Skip;
    }
    if let Some(defer_until) =
        quota_deferral_until_with_min_remaining(account.usage.as_ref(), now, min_remaining_percent)
    {
        return RecoveryEligibility::DeferUntil(defer_until);
    }
    let last_attempt_at = summary
        .last_recovery_attempt_at
        .unwrap_or(summary.checked_at)
        .max(summary.checked_at);

    // 克制模式下：若 5h 窗口已重置归零（0% 沉睡状态），至少距上次尝试满 6 小时才唤醒，避免反复白激活 5h 窗口。
    if conservative
        && is_idle_unactivated_five_hour_window(account.usage.as_ref())
        && now.saturating_sub(last_attempt_at) < RECOVERY_IDLE_WINDOW_MIN_INTERVAL_SECS
    {
        return RecoveryEligibility::Wait;
    }

    if summary.next_recovery_at.is_none_or(|ts| now >= ts) {
        return RecoveryEligibility::Due;
    }

    // 若上一次探测因网络/临时错误失败，绝不允许窗口重置条件绕过 30 分钟错误退避（修复断网时每 60 秒狂刷探针 Bug）。
    if summary.error.is_some() {
        return RecoveryEligibility::Wait;
    }

    let crossed_disabled_reset = summary.disabled_window_reset_at.is_some_and(|reset_ts| {
        now.saturating_sub(last_attempt_at) >= RECOVERY_MIN_INTERVAL_SECS
            && last_attempt_at < reset_ts
            && reset_ts.saturating_add(RECOVERY_WINDOW_RESET_LEAD_SECS) <= now
    });
    if crossed_disabled_reset
        || window_reset_allows_early_recovery(last_attempt_at, account.usage.as_ref(), now)
    {
        return RecoveryEligibility::Due;
    }
    RecoveryEligibility::Wait
}

fn recovery_probe_due_with_pacing(
    account: &StoredAccount,
    summary: &AccountFingerprintSummary,
    now: i64,
    conservative: bool,
) -> RecoveryEligibility {
    recovery_probe_due_with_pacing_and_floor(account, summary, now, conservative, 0.0)
}

fn recovery_probe_due(
    account: &StoredAccount,
    summary: &AccountFingerprintSummary,
    now: i64,
) -> RecoveryEligibility {
    recovery_probe_due_with_pacing(account, summary, now, false)
}

fn clear_recovery_schedule(summary: &mut AccountFingerprintSummary) {
    summary.auto_disabled_by_fingerprint = false;
    summary.auto_disabled_at = None;
    summary.recovery_attempts = 0;
    summary.next_recovery_at = None;
    summary.disabled_window_reset_at = None;
}

/// 仅当本次探测中**所有非跳过模型均无报错、有效识别、且未触发阻塞降智/置信度不足**，
/// 并且合并后摘要也不再存在阻塞降智/uncertain 时，才允许自动重新启用已停用账号。
fn can_reenable_from_probe(
    summary: &AccountFingerprintSummary,
    stored: &AccountFingerprintSummary,
) -> bool {
    if summary.error.is_some()
        || summary.uncertain
        || summary.has_blocking_degradation()
        || stored.uncertain
        || stored.has_blocking_degradation()
    {
        return false;
    }
    let probes = summary.resolved_probes();
    if probes.is_empty() {
        return !summary.detected_model.is_empty();
    }
    let active: Vec<&ModelFingerprintProbe> = probes.into_iter().filter(|p| !p.skipped).collect();
    !active.is_empty()
        && active.iter().all(|p| {
            p.error.is_none()
                && !p.detected_model.is_empty()
                && !p.uncertain
                && (!p.degraded || p.fallback_matched)
        })
}

async fn persist_probe_outcome(
    app: &AppHandle,
    state: &AppState,
    account_key: &str,
    summary: &AccountFingerprintSummary,
    preserve_untouched_models: bool,
) -> Result<(Option<bool>, AccountFingerprintSummary), String> {
    let (final_enabled, stored_summary, any_fresh_valid) = {
        let _guard = state.store_lock.lock().await;
        let mut store = load_store(app)?;
        let account_exists = store
            .accounts
            .iter()
            .any(|account| account.account_key() == account_key);
        if !account_exists {
            return Ok((None, summary.clone()));
        }

        let prev_summary = store.settings.account_fingerprints.get(account_key).cloned();
        let representative_usage = store
            .accounts
            .iter()
            .filter(|account| account.account_key() == account_key)
            .find_map(|account| account.usage.clone());

        let mut stored = merge_fingerprint_summary_with_mode(
            prev_summary.as_ref(),
            summary,
            preserve_untouched_models,
        );

        let any_fresh_valid = summary
            .resolved_probes()
            .into_iter()
            .any(|p| p.error.is_none() && !p.detected_model.is_empty())
            || (summary.error.is_none() && !summary.detected_model.is_empty());

        let blocking_degraded = summary.has_blocking_degradation();
        let all_clean = can_reenable_from_probe(summary, &stored);
        let conservative = store.settings.fingerprint_conservative_pacing;
        let now = summary.checked_at;
        stored.last_recovery_attempt_at = Some(now);
        let resolved_enabled = if any_fresh_valid && blocking_degraded {
            for account in &mut store.accounts {
                if account.account_key() == account_key {
                    account.api_proxy_enabled = false;
                    account.updated_at = now;
                }
            }
            let was_auto_disabled = prev_summary
                .as_ref()
                .is_some_and(|prev| prev.auto_disabled_by_fingerprint);
            let recent_relapse = !was_auto_disabled
                && prev_summary
                    .as_ref()
                    .and_then(|prev| prev.last_reenabled_at)
                    .is_some_and(|ts| now.saturating_sub(ts) < RECOVERY_RELAPSE_WINDOW_SECS);
            let next_attempts = if was_auto_disabled {
                prev_summary
                    .as_ref()
                    .map_or(1, |prev| prev.recovery_attempts.saturating_add(1))
            } else if recent_relapse {
                // 刚恢复启用 3 小时内即复发降智：直接提高退避起点避免反复横跳。
                2
            } else {
                0
            };
            stored.auto_disabled_by_fingerprint = true;
            stored.auto_disabled_at = prev_summary
                .as_ref()
                .and_then(|prev| prev.auto_disabled_at)
                .or(Some(now));
            stored.disabled_window_reset_at = capture_window_reset_at(representative_usage.as_ref())
                .or_else(|| {
                    prev_summary
                        .as_ref()
                        .and_then(|prev| prev.disabled_window_reset_at)
                });
            stored.recovery_attempts = next_attempts;
            stored.next_recovery_at = Some(compute_next_recovery_at_with_pacing(
                now,
                next_attempts,
                representative_usage.as_ref(),
                conservative,
                recovery_schedule_jitter_secs(conservative),
            ));
            Some(false)
        } else if all_clean {
            let was_auto_disabled = prev_summary
                .as_ref()
                .is_some_and(|prev| prev.auto_disabled_by_fingerprint);
            if was_auto_disabled {
                for account in &mut store.accounts {
                    if account.account_key() == account_key {
                        account.api_proxy_enabled = true;
                        account.updated_at = now;
                    }
                }
            }
            clear_recovery_schedule(&mut stored);
            if was_auto_disabled {
                stored.last_reenabled_at = Some(now);
            }
            store
                .accounts
                .iter()
                .find(|account| account.account_key() == account_key)
                .map(|account| account.api_proxy_enabled)
        } else {
            if let Some(prev) = prev_summary.as_ref() {
                stored.auto_disabled_by_fingerprint = prev.auto_disabled_by_fingerprint;
                stored.auto_disabled_at = prev.auto_disabled_at;
                stored.disabled_window_reset_at = prev.disabled_window_reset_at;
                if prev.auto_disabled_by_fingerprint {
                    // 若恢复探测结果持续为 uncertain（非临时网络故障），纳入指数退避避免 30 分钟无限循环烧额度。
                    if summary.error.is_none() && (summary.uncertain || stored.uncertain) {
                        let next_attempts = prev.recovery_attempts.saturating_add(1);
                        stored.recovery_attempts = next_attempts;
                        stored.next_recovery_at = Some(compute_next_recovery_at_with_pacing(
                            now,
                            next_attempts,
                            representative_usage.as_ref(),
                            conservative,
                            recovery_schedule_jitter_secs(conservative),
                        ));
                    } else {
                        stored.recovery_attempts = prev.recovery_attempts;
                        stored.next_recovery_at = Some(compute_transient_recovery_retry_at(
                            now,
                            summary.error.as_deref(),
                            representative_usage.as_ref(),
                        ));
                    }
                } else {
                    stored.recovery_attempts = prev.recovery_attempts;
                    stored.next_recovery_at = prev.next_recovery_at;
                }
            }
            store
                .accounts
                .iter()
                .find(|account| account.account_key() == account_key)
                .map(|account| account.api_proxy_enabled)
        };

        store
            .settings
            .account_fingerprints
            .insert(account_key.to_string(), stored.clone());
        save_store(app, &store)?;
        (resolved_enabled, stored, any_fresh_valid)
    };

    if final_enabled == Some(false) && any_fresh_valid && summary.has_blocking_degradation() {
        let api_proxy = state.api_proxy.lock().await;
        if let Some(handle) = api_proxy.as_ref() {
            let mut snapshot = handle.shared.lock().await;
            if snapshot.active_account_key.as_deref() == Some(account_key) {
                snapshot.active_account_key = None;
                snapshot.active_account_id = None;
                snapshot.active_account_label = None;
                snapshot.sequential_account_key = None;
            }
            snapshot
                .sequential_session_affinity
                .retain(|_, affinity| affinity.account_key != account_key);
        }
    }

    Ok((final_enabled, stored_summary))
}

fn select_probe_targets(
    accounts: &[StoredAccount],
    requested_ids: Option<&[String]>,
) -> Vec<StoredAccount> {
    let mut seen_keys = std::collections::HashSet::new();
    let mut targets = Vec::new();
    for account in accounts {
        if matches!(account.source_kind, AccountSourceKind::Relay) {
            continue;
        }
        let key = account.account_key();
        if let Some(filter) = requested_ids.filter(|ids| !ids.is_empty()) {
            let matched = filter.iter().any(|item| item == &account.id || item == &key);
            if !matched {
                continue;
            }
        }
        if seen_keys.insert(key) {
            targets.push(account.clone());
        }
    }
    targets
}

pub(crate) async fn probe_account_fingerprints_internal(
    app: &AppHandle,
    state: &AppState,
    account_ids: Option<Vec<String>>,
    models: Option<Vec<String>>,
    model: Option<String>,
) -> Result<ProbeAccountFingerprintsResult, String> {
    detector()?;

    let (targets, configured_models, configured_fallback_models, conservative_pacing) = {
        let _guard = state.store_lock.lock().await;
        let store = load_store(app)?;
        (
            select_probe_targets(&store.accounts, account_ids.as_deref()),
            store.settings.fingerprint_probe_models,
            store.settings.fingerprint_fallback_models,
            store.settings.fingerprint_conservative_pacing,
        )
    };
    if targets.is_empty() {
        return Err("没有可检测指纹的 ChatGPT 账号".to_string());
    }

    let fallback_models = normalize_fingerprint_fallback_models(configured_fallback_models);
    sync_runtime_fallback_models(&fallback_models);
    sync_runtime_conservative_pacing(conservative_pacing);
    let target_models = if let Some(explicit_models) = models {
        let filtered: Vec<String> = explicit_models
            .into_iter()
            .filter(|m| !m.trim().is_empty())
            .collect();
        if filtered.is_empty() {
            normalize_fingerprint_probe_models(configured_models)
        } else {
            normalize_fingerprint_probe_models(filtered)
        }
    } else if let Some(single_model) = model.filter(|m| !m.trim().is_empty()) {
        normalize_fingerprint_probe_models(vec![single_model])
    } else {
        normalize_fingerprint_probe_models(configured_models)
    };

    let is_batch = targets.len() > 1;
    let concurrency = if conservative_pacing && is_batch {
        PROBE_ACCOUNT_CONCURRENCY_CONSERVATIVE
    } else {
        PROBE_ACCOUNT_CONCURRENCY
    };
    let serialize_samples = conservative_pacing && is_batch;

    let mut tasks = stream::iter(targets.into_iter().enumerate().map(|(index, account)| {
        let target_models = target_models.clone();
        let fallback_models = fallback_models.clone();
        async move {
            if conservative_pacing && is_batch && index > 0 {
                let jitter =
                    (Uuid::new_v4().as_bytes()[0] as u64) % (PROBE_BATCH_STAGGER_SPAN_MS + 1);
                tokio::time::sleep(Duration::from_millis(PROBE_BATCH_STAGGER_MIN_MS + jitter))
                    .await;
            }
            // 每个账号独占独立 HTTP 客户端与连接池，防止批量检测时多号复用同一条 TCP/TLS/HTTP2 连接。
            let account_key = account.account_key();
            let client = match reqwest::Client::builder()
                .timeout(Duration::from_secs(PROBE_ATTEMPT_TIMEOUT_SECS))
                .pool_max_idle_per_host(2)
                .build()
            {
                Ok(client) => client,
                Err(e) => {
                    return (
                        account_key,
                        error_summary(
                            &target_models,
                            0,
                            None,
                            format!("创建指纹探测 HTTP 客户端失败: {e}"),
                        ),
                    );
                }
            };
            probe_single_account_with_pacing(
                app,
                state,
                account,
                &target_models,
                &fallback_models,
                &client,
                None,
                serialize_samples,
            )
            .await
        }
    }))
    .buffer_unordered(concurrency);

    while let Some((account_key, summary)) = tasks.next().await {
        let (final_enabled, stored_summary) =
            persist_probe_outcome(app, state, &account_key, &summary, false).await?;
        let probe_succeeded = summary.error.is_none();
        let confirmed_degraded = probe_succeeded && summary.has_blocking_degradation();
        sentinel_tracker_complete_probe(
            &account_key,
            stored_summary.checked_at,
            confirmed_degraded,
            probe_succeeded,
            false,
        );
        emit_sentinel_alerts(app);
        let status = if summary.error.is_some() {
            "error"
        } else {
            "done"
        };
        let total = stored_summary.total_samples.max(1);
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key,
                status: status.to_string(),
                completed_samples: total,
                total_samples: total,
                message: summary.error.clone(),
                summary: Some(stored_summary),
                api_proxy_enabled: final_enabled,
                trigger: None,
            },
        );
    }

    let accounts = account_service::list_accounts_internal(app, state).await?;
    let account_fingerprints = {
        let _guard = state.store_lock.lock().await;
        load_store(app)?.settings.account_fingerprints
    };
    Ok(ProbeAccountFingerprintsResult {
        accounts,
        account_fingerprints,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SentinelVerdict {
    Healthy,
    /// Persistent 模式（reasoning.effort=disabled）等由模型自主分配思考深度的流量：
    /// 不触发低思考误报、不误清重推理档位已累计的可疑 streak，但仍计入周期健康抽检。
    PassiveTraffic,
    SuspiciousLowReasoning,
    ImmediateModelMismatch,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SentinelTriggerReason {
    ImmediateModelMismatch,
    SuspiciousLowReasoning,
    PeriodicAudit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SentinelTrigger {
    account_key: String,
    reason: SentinelTriggerReason,
    trigger_model: String,
}

#[derive(Debug, Clone, Default)]
struct SoftDegradeStreak {
    samples: Vec<i64>,
    long_context_hits: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftBaselineOutcome {
    NotSubstantive,
    HealthyBaseline,
    SoftDrop { triggered_alert: bool },
}

#[derive(Default)]
struct SentinelTracker {
    streaks: HashMap<String, usize>,
    low_reasoning_long_context_hits: HashMap<String, usize>,
    healthy_calls: HashMap<String, usize>,
    last_probed_at: HashMap<String, i64>,
    last_audit_at: HashMap<String, i64>,
    last_mismatch_probe_at: HashMap<String, i64>,
    last_low_reasoning_clean_at: HashMap<String, i64>,
    quarantined_until: HashMap<String, i64>,
    /// 仅可疑/失配触发的探测会降权候选账号，避免定期健康抽检打断顺序会话亲和与 Prompt Cache。
    in_flight_suspect: HashSet<String>,
    in_flight_audit: HashSet<String>,
    waiters: HashMap<String, Vec<oneshot::Sender<bool>>>,
    /// 按 (account_key, normalized_model, effort) 记录健康重推理思考 token 滑动窗口。
    account_reasoning_windows: HashMap<(String, String, String), VecDeque<i64>>,
    /// 按 (normalized_model, effort) 记录全池健康重推理思考 token 滑动窗口（用于新号冷启动基线）。
    pool_reasoning_windows: HashMap<(String, String), VecDeque<i64>>,
    soft_degrade_streaks: HashMap<String, SoftDegradeStreak>,
    soft_degrade_strikes: HashMap<String, u32>,
    effort_mismatch_strikes: HashMap<String, u32>,
    active_alerts: HashMap<String, AccountSentinelAlert>,
    alerts_version: u64,
}

fn sentinel_tracker() -> &'static StdMutex<SentinelTracker> {
    static TRACKER: OnceLock<StdMutex<SentinelTracker>> = OnceLock::new();
    TRACKER.get_or_init(|| StdMutex::new(SentinelTracker::default()))
}

fn lock_sentinel_tracker() -> std::sync::MutexGuard<'static, SentinelTracker> {
    sentinel_tracker()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn is_account_temporarily_deprioritized(account_key: &str) -> bool {
    let now = now_unix_seconds();
    lock_sentinel_tracker().is_temporarily_deprioritized(account_key, now)
}

pub(crate) fn quarantine_account_on_mismatch(account_key: &str) {
    let now = now_unix_seconds();
    lock_sentinel_tracker().quarantine_on_mismatch(account_key, now);
}

pub(crate) fn clear_account_runtime_quarantine(account_key: &str) {
    lock_sentinel_tracker().clear_quarantine(account_key);
}

pub(crate) fn list_active_sentinel_alerts_internal() -> HashMap<String, AccountSentinelAlert> {
    let now = now_unix_seconds();
    lock_sentinel_tracker().active_alerts_snapshot(now)
}

fn emit_sentinel_alerts(app: &AppHandle) {
    let alerts = list_active_sentinel_alerts_internal();
    let _ = app.emit(ACCOUNT_SENTINEL_ALERT_UPDATED_EVENT, alerts);
}

pub(crate) fn clear_account_sentinel_alert_internal(
    app: &AppHandle,
    account_key: &str,
) -> HashMap<String, AccountSentinelAlert> {
    let now = now_unix_seconds();
    let alerts = {
        let mut tracker = lock_sentinel_tracker();
        tracker.clear_quarantine(account_key);
        tracker.active_alerts_snapshot(now)
    };
    let _ = app.emit(ACCOUNT_SENTINEL_ALERT_UPDATED_EVENT, alerts.clone());
    alerts
}

fn median_i64(values: &[i64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid] as f64)
    } else {
        Some((sorted[mid - 1] as f64 + sorted[mid] as f64) / 2.0)
    }
}

fn median_deque_i64(values: &VecDeque<i64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<i64> = values.iter().copied().collect();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid] as f64)
    } else {
        Some((sorted[mid - 1] as f64 + sorted[mid] as f64) / 2.0)
    }
}

fn push_bounded_deque(deque: &mut VecDeque<i64>, value: i64, cap: usize) {
    if deque.len() >= cap {
        deque.pop_front();
    }
    deque.push_back(value);
}

fn is_substantive_heavy_reasoning_turn(obs: &ProxySentinelObservation) -> bool {
    let input_tokens = obs.input_tokens.unwrap_or(0);
    let output_tokens = obs.output_tokens.unwrap_or(0);
    if input_tokens < SOFT_DEGRADE_MIN_INPUT_TOKENS || output_tokens < SOFT_DEGRADE_MIN_OUTPUT_TOKENS
    {
        return false;
    }
    if let Some(cached) = obs.cached_input_tokens {
        let uncached_input = input_tokens.saturating_sub(cached);
        if uncached_input < SOFT_DEGRADE_MIN_UNCACHED_INPUT_TOKENS
            && output_tokens < SOFT_DEGRADE_MIN_CACHED_OUTPUT_TOKENS
        {
            return false;
        }
    }
    true
}

fn normalize_sentinel_effort_bucket(effort: Option<&str>) -> Option<String> {
    let lower = effort?.trim().to_ascii_lowercase();
    match lower.as_str() {
        "high" | "xhigh" | "max" | "ultra" => Some(lower),
        _ => None,
    }
}

fn sentinel_tracker_complete_probe(
    account_key: &str,
    checked_at: i64,
    confirmed_degraded: bool,
    clear_quarantine: bool,
    was_low_reasoning_clean: bool,
) {
    let waiters = lock_sentinel_tracker().mark_probe_completed(
        account_key,
        checked_at,
        confirmed_degraded,
        clear_quarantine,
        was_low_reasoning_clean,
    );
    for tx in waiters {
        let _ = tx.send(confirmed_degraded);
    }
}

fn is_sentinel_non_lightweight_model(model: &str) -> bool {
    let model_lower = model.trim().to_ascii_lowercase();
    if model_lower.is_empty() {
        return false;
    }
    !["luna", "mini", "nano", "spark"]
        .iter()
        .any(|needle| model_lower.contains(needle))
}

fn is_heavy_reasoning_target(model: &str, effort: Option<&str>) -> bool {
    let Some(effort) = effort else {
        return false;
    };
    let effort_lower = effort.trim().to_ascii_lowercase();
    if !matches!(effort_lower.as_str(), "high" | "xhigh" | "max" | "ultra") {
        return false;
    }
    is_sentinel_non_lightweight_model(model)
}

fn is_persistent_sentinel_target(model: &str, effort: Option<&str>) -> bool {
    let Some(effort) = effort else {
        return false;
    };
    let effort_lower = effort.trim().to_ascii_lowercase();
    matches!(effort_lower.as_str(), "disabled" | "persistent")
        && is_sentinel_non_lightweight_model(model)
}

fn classify_sentinel_observation_with_fallbacks(
    obs: &ProxySentinelObservation,
    fallback_models: &[String],
) -> SentinelVerdict {
    if let Some(resp_model) = obs.response_model.as_deref() {
        if proxy_service::is_upstream_response_model_degraded_with_fallbacks(
            &obs.model,
            resp_model,
            fallback_models,
        ) {
            return SentinelVerdict::ImmediateModelMismatch;
        }
    }
    if is_persistent_sentinel_target(&obs.model, obs.reasoning_effort.as_deref()) {
        if obs
            .reasoning_tokens
            .is_some_and(|tokens| tokens >= SENTINEL_HEALTHY_REASONING_THRESHOLD)
        {
            return SentinelVerdict::Healthy;
        }
        if obs.output_tokens.unwrap_or(0) >= SENTINEL_MIN_OUTPUT_TOKENS {
            return SentinelVerdict::PassiveTraffic;
        }
        return SentinelVerdict::Ignored;
    }
    if !is_heavy_reasoning_target(&obs.model, obs.reasoning_effort.as_deref()) {
        return SentinelVerdict::Ignored;
    }
    let Some(reasoning_tokens) = obs.reasoning_tokens else {
        return SentinelVerdict::Ignored;
    };
    if reasoning_tokens >= SENTINEL_HEALTHY_REASONING_THRESHOLD {
        return SentinelVerdict::Healthy;
    }
    let input_tokens = obs.input_tokens.unwrap_or(0);
    let output_tokens = obs.output_tokens.unwrap_or(0);
    if reasoning_tokens <= SENTINEL_LOW_REASONING_THRESHOLD
        && input_tokens >= SENTINEL_MIN_INPUT_TOKENS
        && output_tokens >= SENTINEL_MIN_OUTPUT_TOKENS
    {
        // Agent 多轮工具调用常伴随极高 cached_input + 极短工具调用 JSON 输出：
        // 若已知 cached_input_tokens，需满足“新增未缓存输入足够”或“输出足够长”，降低假阳性。
        if let Some(cached) = obs.cached_input_tokens {
            let uncached_input = input_tokens.saturating_sub(cached);
            if uncached_input < SENTINEL_MIN_UNCACHED_INPUT_TOKENS
                && output_tokens < SENTINEL_MIN_CACHED_CALL_OUTPUT_TOKENS
            {
                return SentinelVerdict::Ignored;
            }
        }
        return SentinelVerdict::SuspiciousLowReasoning;
    }
    SentinelVerdict::Ignored
}

impl SentinelTracker {
    fn is_in_flight(&self, account_key: &str) -> bool {
        self.in_flight_suspect.contains(account_key) || self.in_flight_audit.contains(account_key)
    }

    fn is_busy_or_cooling_down(&self, account_key: &str, now: i64) -> bool {
        self.is_in_flight(account_key)
            || self
                .last_probed_at
                .get(account_key)
                .is_some_and(|&ts| now.saturating_sub(ts) < SENTINEL_COOLDOWN_SECS)
    }

    fn is_audit_cooling_down(&self, account_key: &str, now: i64) -> bool {
        let audit_cooldown = if is_conservative_pacing_enabled() {
            SENTINEL_AUDIT_COOLDOWN_CONSERVATIVE_SECS
        } else {
            SENTINEL_AUDIT_COOLDOWN_SECS
        };
        self.is_in_flight(account_key)
            || self
                .last_probed_at
                .get(account_key)
                .is_some_and(|&ts| now.saturating_sub(ts) < SENTINEL_COOLDOWN_SECS)
            || self
                .last_audit_at
                .get(account_key)
                .is_some_and(|&ts| now.saturating_sub(ts) < audit_cooldown)
    }

    fn is_temporarily_deprioritized(&self, account_key: &str, now: i64) -> bool {
        self.in_flight_suspect.contains(account_key)
            || self
                .quarantined_until
                .get(account_key)
                .is_some_and(|&until| now < until)
    }

    fn quarantine_for(&mut self, account_key: &str, duration_secs: i64, now: i64) -> i64 {
        let until = now.saturating_add(duration_secs.max(1));
        let entry = self
            .quarantined_until
            .entry(account_key.to_string())
            .and_modify(|prev| *prev = (*prev).max(until))
            .or_insert(until);
        *entry
    }

    fn quarantine_on_mismatch(&mut self, account_key: &str, now: i64) {
        self.quarantine_for(account_key, SENTINEL_MISMATCH_QUARANTINE_SECS, now);
    }

    fn set_active_alert(&mut self, alert: AccountSentinelAlert) {
        self.active_alerts.insert(alert.account_key.clone(), alert);
        self.alerts_version = self.alerts_version.saturating_add(1);
    }

    fn clear_active_alert(&mut self, account_key: &str) {
        if self.active_alerts.remove(account_key).is_some() {
            self.alerts_version = self.alerts_version.saturating_add(1);
        }
    }

    fn active_alerts_snapshot(&mut self, now: i64) -> HashMap<String, AccountSentinelAlert> {
        let before = self.active_alerts.len();
        self.active_alerts
            .retain(|_, alert| alert.quarantined_until > now);
        if self.active_alerts.len() != before {
            self.alerts_version = self.alerts_version.saturating_add(1);
        }
        self.active_alerts.clone()
    }

    fn clear_quarantine(&mut self, account_key: &str) {
        self.quarantined_until.remove(account_key);
        self.streaks.insert(account_key.to_string(), 0);
        self.low_reasoning_long_context_hits.remove(account_key);
        self.healthy_calls.insert(account_key.to_string(), 0);
        self.last_low_reasoning_clean_at.remove(account_key);
        self.soft_degrade_streaks.remove(account_key);
        self.soft_degrade_strikes.remove(account_key);
        self.effort_mismatch_strikes.remove(account_key);
        self.clear_active_alert(account_key);
    }

    fn reference_reasoning_baseline(
        &self,
        account_key: &str,
        normalized_model: &str,
        effort_bucket: &str,
    ) -> Option<f64> {
        if let Some(window) = self.account_reasoning_windows.get(&(
            account_key.to_string(),
            normalized_model.to_string(),
            effort_bucket.to_string(),
        )) {
            if window.len() >= SOFT_DEGRADE_BASELINE_MIN_SAMPLES {
                return median_deque_i64(window);
            }
        }
        self.pool_reasoning_windows
            .get(&(normalized_model.to_string(), effort_bucket.to_string()))
            .filter(|window| window.len() >= SOFT_DEGRADE_BASELINE_MIN_SAMPLES)
            .and_then(median_deque_i64)
    }

    fn record_healthy_reasoning_baseline(
        &mut self,
        account_key: &str,
        normalized_model: &str,
        effort_bucket: &str,
        reasoning_tokens: i64,
    ) {
        let account_window = self
            .account_reasoning_windows
            .entry((
                account_key.to_string(),
                normalized_model.to_string(),
                effort_bucket.to_string(),
            ))
            .or_default();
        push_bounded_deque(account_window, reasoning_tokens, SOFT_DEGRADE_ACCOUNT_WINDOW);

        let pool_window = self
            .pool_reasoning_windows
            .entry((normalized_model.to_string(), effort_bucket.to_string()))
            .or_default();
        push_bounded_deque(pool_window, reasoning_tokens, SOFT_DEGRADE_POOL_WINDOW);
    }

    fn clear_soft_or_effort_alert_if_present(&mut self, account_key: &str) {
        let should_clear = self.active_alerts.get(account_key).is_some_and(|alert| {
            matches!(
                alert.kind.as_str(),
                "soft_degraded" | "long_context_soft_degraded" | "effort_mismatch"
            )
        });
        if should_clear {
            self.quarantined_until.remove(account_key);
            self.clear_active_alert(account_key);
        }
    }

    /// 零额外请求的真实流量“同权重软降智（思考预算骤降）”基线监测：
    /// 仅在重推理档位的实质性长任务上建立分桶中位数基线，连续 4 次骤降超过 75% 且思考占比 < 20% 时，
    /// 直接进行临时软降权并推送运行时预警，绝不主动发题库/探针轰炸号池。
    fn observe_heavy_reasoning_baseline(
        &mut self,
        obs: &ProxySentinelObservation,
        reasoning_tokens: i64,
        now: i64,
    ) -> SoftBaselineOutcome {
        let Some(effort_bucket) = normalize_sentinel_effort_bucket(obs.reasoning_effort.as_deref())
        else {
            return SoftBaselineOutcome::NotSubstantive;
        };
        let norm_model = proxy_service::normalize_model_for_fingerprint(&obs.model);
        let norm_model = if norm_model.is_empty() {
            obs.model.trim().to_ascii_lowercase()
        } else {
            norm_model
        };
        if !is_substantive_heavy_reasoning_turn(obs) {
            if reasoning_tokens >= SOFT_DEGRADE_HEALTHY_ABSOLUTE_TOKENS {
                self.soft_degrade_streaks.remove(&obs.account_key);
                self.soft_degrade_strikes.remove(&obs.account_key);
                self.effort_mismatch_strikes.remove(&obs.account_key);
                self.clear_soft_or_effort_alert_if_present(&obs.account_key);
            }
            return SoftBaselineOutcome::NotSubstantive;
        }

        let baseline =
            self.reference_reasoning_baseline(&obs.account_key, &norm_model, &effort_bucket);
        let output_tokens = obs.output_tokens.unwrap_or(0).max(1);
        let is_soft_drop = baseline.is_some_and(|base| {
            if base < SOFT_DEGRADE_MIN_BASELINE_MEDIAN {
                return false;
            }
            let drop_threshold = (base * SOFT_DEGRADE_DROP_RATIO_OF_BASELINE)
                .clamp(SOFT_DEGRADE_DROP_FLOOR_TOKENS, SOFT_DEGRADE_DROP_CEILING_TOKENS);
            (reasoning_tokens as f64) < drop_threshold
                && (reasoning_tokens as f64)
                    < (output_tokens as f64) * SOFT_DEGRADE_MAX_REASONING_TO_OUTPUT_RATIO
        });

        if is_soft_drop {
            let is_long_context =
                obs.input_tokens.unwrap_or(0) >= SOFT_DEGRADE_LONG_CONTEXT_INPUT_TOKENS;
            let streak = self
                .soft_degrade_streaks
                .entry(obs.account_key.clone())
                .or_default();
            streak.samples.push(reasoning_tokens);
            if is_long_context {
                streak.long_context_hits = streak.long_context_hits.saturating_add(1);
            }
            if streak.samples.len() < SOFT_DEGRADE_CONSECUTIVE_THRESHOLD {
                return SoftBaselineOutcome::SoftDrop {
                    triggered_alert: false,
                };
            }
            let observed_median = median_i64(&streak.samples)
                .map(|v| v.round() as i64)
                .unwrap_or(reasoning_tokens);
            let long_context = streak.long_context_hits >= 2;
            self.soft_degrade_streaks.remove(&obs.account_key);

            let strikes = {
                let entry = self
                    .soft_degrade_strikes
                    .entry(obs.account_key.clone())
                    .or_insert(0);
                *entry = entry.saturating_add(1);
                *entry
            };
            let idx = (strikes.saturating_sub(1) as usize)
                .min(SOFT_DEGRADE_QUARANTINE_BACKOFF_SECS.len() - 1);
            let duration = SOFT_DEGRADE_QUARANTINE_BACKOFF_SECS[idx];
            let until = self.quarantine_for(&obs.account_key, duration, now);
            let baseline_median_tokens = baseline.map(|v| v.round() as i64);
            let kind = if long_context {
                "long_context_soft_degraded"
            } else {
                "soft_degraded"
            };
            self.set_active_alert(AccountSentinelAlert {
                account_key: obs.account_key.clone(),
                kind: kind.to_string(),
                model: norm_model.clone(),
                effort: Some(effort_bucket.clone()),
                baseline_median_tokens,
                observed_tokens: Some(observed_median),
                long_context,
                strikes,
                triggered_at: now,
                quarantined_until: until,
            });
            log::warn!(
                "FINGERPRINT_SENTINEL action=soft_degrade_quarantine kind={} account={} model={} effort={} baseline={:?} observed={} strikes={} quarantine_secs={}",
                kind,
                obs.account_key,
                norm_model,
                effort_bucket,
                baseline_median_tokens,
                observed_median,
                strikes,
                duration
            );
            return SoftBaselineOutcome::SoftDrop {
                triggered_alert: true,
            };
        }

        let qualifies_healthy_reset = reasoning_tokens >= SOFT_DEGRADE_HEALTHY_ABSOLUTE_TOKENS
            || baseline.is_some_and(|base| {
                (reasoning_tokens as f64) >= base * SOFT_DEGRADE_HEALTHY_RESET_RATIO
            });
        if qualifies_healthy_reset {
            self.soft_degrade_streaks.remove(&obs.account_key);
            self.soft_degrade_strikes.remove(&obs.account_key);
            self.effort_mismatch_strikes.remove(&obs.account_key);
            self.low_reasoning_long_context_hits.remove(&obs.account_key);
            self.clear_soft_or_effort_alert_if_present(&obs.account_key);
        }
        if reasoning_tokens >= SENTINEL_HEALTHY_REASONING_THRESHOLD {
            self.record_healthy_reasoning_baseline(
                &obs.account_key,
                &norm_model,
                &effort_bucket,
                reasoning_tokens,
            );
            return SoftBaselineOutcome::HealthyBaseline;
        }
        SoftBaselineOutcome::NotSubstantive
    }

    fn push_waiter(&mut self, account_key: &str, waiter: Option<oneshot::Sender<bool>>) {
        if let Some(tx) = waiter {
            self.waiters
                .entry(account_key.to_string())
                .or_default()
                .push(tx);
        }
    }

    fn trigger_probe(
        &mut self,
        account_key: &str,
        trigger_model: &str,
        now: i64,
        reason: SentinelTriggerReason,
    ) -> SentinelTrigger {
        self.streaks.insert(account_key.to_string(), 0);
        self.healthy_calls.insert(account_key.to_string(), 0);
        self.last_probed_at.insert(account_key.to_string(), now);
        match reason {
            SentinelTriggerReason::PeriodicAudit => {
                self.last_audit_at.insert(account_key.to_string(), now);
                self.in_flight_audit.insert(account_key.to_string());
            }
            SentinelTriggerReason::ImmediateModelMismatch => {
                self.last_mismatch_probe_at
                    .insert(account_key.to_string(), now);
                self.in_flight_suspect.insert(account_key.to_string());
                self.quarantine_on_mismatch(account_key, now);
            }
            SentinelTriggerReason::SuspiciousLowReasoning => {
                self.in_flight_suspect.insert(account_key.to_string());
                let until = now.saturating_add(SENTINEL_PROBING_QUARANTINE_SECS);
                self.quarantined_until
                    .entry(account_key.to_string())
                    .and_modify(|prev| *prev = (*prev).max(until))
                    .or_insert(until);
            }
        }
        SentinelTrigger {
            account_key: account_key.to_string(),
            reason,
            trigger_model: trigger_model.to_string(),
        }
    }

    fn record_dispatch_with_fallbacks(
        &mut self,
        obs: &ProxySentinelObservation,
        fallback_models: &[String],
        waiter: Option<oneshot::Sender<bool>>,
        now: i64,
    ) -> Option<SentinelTrigger> {
        let verdict = classify_sentinel_observation_with_fallbacks(obs, fallback_models);
        match verdict {
            SentinelVerdict::ImmediateModelMismatch => {
                let until = self.quarantine_for(
                    &obs.account_key,
                    SENTINEL_MISMATCH_QUARANTINE_SECS,
                    now,
                );
                let norm_model = proxy_service::normalize_model_for_fingerprint(&obs.model);
                self.set_active_alert(AccountSentinelAlert {
                    account_key: obs.account_key.clone(),
                    kind: "model_mismatch".to_string(),
                    model: if norm_model.is_empty() {
                        obs.model.clone()
                    } else {
                        norm_model
                    },
                    effort: obs.reasoning_effort.clone(),
                    baseline_median_tokens: None,
                    observed_tokens: obs.reasoning_tokens,
                    long_context: obs.input_tokens.unwrap_or(0)
                        >= SOFT_DEGRADE_LONG_CONTEXT_INPUT_TOKENS,
                    strikes: 1,
                    triggered_at: now,
                    quarantined_until: until,
                });
                if self.is_in_flight(&obs.account_key) {
                    self.push_waiter(&obs.account_key, waiter);
                    return None;
                }
                // 上游明牌返回降级模型属于硬证据：仅做 60s 防抖，不被历史正常探针的 15 分钟冷却挡住。
                if self
                    .last_mismatch_probe_at
                    .get(&obs.account_key)
                    .is_some_and(|&ts| now.saturating_sub(ts) < SENTINEL_MISMATCH_DEBOUNCE_SECS)
                {
                    if let Some(tx) = waiter {
                        let _ = tx.send(true);
                    }
                    return None;
                }
                self.push_waiter(&obs.account_key, waiter);
                Some(self.trigger_probe(
                    &obs.account_key,
                    &obs.model,
                    now,
                    SentinelTriggerReason::ImmediateModelMismatch,
                ))
            }
            SentinelVerdict::Healthy | SentinelVerdict::PassiveTraffic => {
                if matches!(verdict, SentinelVerdict::Healthy) {
                    if let Some(rt) = obs.reasoning_tokens {
                        if is_heavy_reasoning_target(&obs.model, obs.reasoning_effort.as_deref()) {
                            if let SoftBaselineOutcome::SoftDrop { triggered_alert } =
                                self.observe_heavy_reasoning_baseline(obs, rt, now)
                            {
                                if let Some(tx) = waiter {
                                    let _ = tx.send(triggered_alert);
                                }
                                return None;
                            }
                        }
                    }
                    self.streaks.insert(obs.account_key.clone(), 0);
                    self.low_reasoning_long_context_hits
                        .remove(&obs.account_key);
                    self.last_low_reasoning_clean_at.remove(&obs.account_key);
                }
                if let Some(tx) = waiter {
                    let _ = tx.send(false);
                }
                if self.is_audit_cooling_down(&obs.account_key, now) {
                    return None;
                }
                let next_healthy = self
                    .healthy_calls
                    .get(&obs.account_key)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1);
                let audit_interval = if is_conservative_pacing_enabled() {
                    SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL_CONSERVATIVE
                } else {
                    SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL
                };
                if next_healthy < audit_interval {
                    self.healthy_calls
                        .insert(obs.account_key.clone(), next_healthy);
                    return None;
                }
                Some(self.trigger_probe(
                    &obs.account_key,
                    &obs.model,
                    now,
                    SentinelTriggerReason::PeriodicAudit,
                ))
            }
            SentinelVerdict::Ignored => {
                let mut replay_degraded = false;
                if let Some(rt) = obs.reasoning_tokens {
                    if is_heavy_reasoning_target(&obs.model, obs.reasoning_effort.as_deref()) {
                        if let SoftBaselineOutcome::SoftDrop { triggered_alert } =
                            self.observe_heavy_reasoning_baseline(obs, rt, now)
                        {
                            replay_degraded = triggered_alert;
                        }
                    }
                }
                if let Some(tx) = waiter {
                    let _ = tx.send(replay_degraded);
                }
                None
            }
            SentinelVerdict::SuspiciousLowReasoning => {
                if self.is_in_flight(&obs.account_key) {
                    self.push_waiter(&obs.account_key, waiter);
                    return None;
                }
                if self.is_busy_or_cooling_down(&obs.account_key, now) {
                    if let Some(tx) = waiter {
                        let _ = tx.send(false);
                    }
                    return None;
                }
                let next_streak = self
                    .streaks
                    .get(&obs.account_key)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1);
                if obs.input_tokens.unwrap_or(0) >= SOFT_DEGRADE_LONG_CONTEXT_INPUT_TOKENS {
                    let hits = self
                        .low_reasoning_long_context_hits
                        .entry(obs.account_key.clone())
                        .or_insert(0);
                    *hits = hits.saturating_add(1);
                }
                if next_streak < SENTINEL_CONSECUTIVE_THRESHOLD {
                    self.streaks.insert(obs.account_key.clone(), next_streak);
                    if let Some(tx) = waiter {
                        let _ = tx.send(false);
                    }
                    return None;
                }
                let long_context_hits = self
                    .low_reasoning_long_context_hits
                    .remove(&obs.account_key)
                    .unwrap_or(0);
                // 若 30 分钟内刚因重推理思考异常触发过 low 档探针且 low 档显示正常，
                // 而重推理流量依然再次连续 3 次思考异常，则疑似“按推理档位/长文本分流降智”：
                // 采用指数退避软隔离（15m -> 30m -> 60m）保护重推理流量并推送预警，不再空耗 low 档探针。
                if self
                    .last_low_reasoning_clean_at
                    .get(&obs.account_key)
                    .is_some_and(|&ts| now.saturating_sub(ts) < SENTINEL_EFFORT_MISMATCH_WINDOW_SECS)
                {
                    self.streaks.insert(obs.account_key.clone(), 0);
                    let strikes = {
                        let entry = self
                            .effort_mismatch_strikes
                            .entry(obs.account_key.clone())
                            .or_insert(0);
                        *entry = entry.saturating_add(1);
                        *entry
                    };
                    let idx = (strikes.saturating_sub(1) as usize)
                        .min(EFFORT_MISMATCH_QUARANTINE_BACKOFF_SECS.len() - 1);
                    let duration = EFFORT_MISMATCH_QUARANTINE_BACKOFF_SECS[idx];
                    let until = self.quarantine_for(&obs.account_key, duration, now);
                    let norm_model = proxy_service::normalize_model_for_fingerprint(&obs.model);
                    let norm_model = if norm_model.is_empty() {
                        obs.model.trim().to_ascii_lowercase()
                    } else {
                        norm_model
                    };
                    let effort_bucket =
                        normalize_sentinel_effort_bucket(obs.reasoning_effort.as_deref());
                    let baseline_median_tokens = effort_bucket.as_deref().and_then(|effort| {
                        self.reference_reasoning_baseline(&obs.account_key, &norm_model, effort)
                            .map(|v| v.round() as i64)
                    });
                    let long_context = long_context_hits >= 2;
                    let kind = if long_context {
                        "long_context_soft_degraded"
                    } else {
                        "effort_mismatch"
                    };
                    self.set_active_alert(AccountSentinelAlert {
                        account_key: obs.account_key.clone(),
                        kind: kind.to_string(),
                        model: norm_model,
                        effort: effort_bucket.or_else(|| obs.reasoning_effort.clone()),
                        baseline_median_tokens,
                        observed_tokens: obs.reasoning_tokens,
                        long_context,
                        strikes,
                        triggered_at: now,
                        quarantined_until: until,
                    });
                    log::warn!(
                        "FINGERPRINT_SENTINEL action=effort_mismatch_quarantine kind={} account={} model={} effort={:?} strikes={} quarantine_secs={}",
                        kind,
                        obs.account_key,
                        obs.model,
                        obs.reasoning_effort,
                        strikes,
                        duration
                    );
                    if let Some(tx) = waiter {
                        let _ = tx.send(true);
                    }
                    return None;
                }
                self.push_waiter(&obs.account_key, waiter);
                Some(self.trigger_probe(
                    &obs.account_key,
                    &obs.model,
                    now,
                    SentinelTriggerReason::SuspiciousLowReasoning,
                ))
            }
        }
    }

    fn record_dispatch(
        &mut self,
        obs: &ProxySentinelObservation,
        waiter: Option<oneshot::Sender<bool>>,
        now: i64,
    ) -> Option<SentinelTrigger> {
        let fallback_models = current_runtime_fallback_models();
        self.record_dispatch_with_fallbacks(obs, &fallback_models, waiter, now)
    }

    #[cfg(test)]
    fn record_observation(&mut self, obs: &ProxySentinelObservation, now: i64) -> Option<String> {
        self.record_dispatch_with_fallbacks(obs, &[], None, now)
            .map(|trigger| trigger.account_key)
    }

    fn mark_probe_completed(
        &mut self,
        account_key: &str,
        checked_at: i64,
        confirmed_degraded: bool,
        clear_quarantine: bool,
        was_low_reasoning_clean: bool,
    ) -> Vec<oneshot::Sender<bool>> {
        self.streaks.insert(account_key.to_string(), 0);
        self.low_reasoning_long_context_hits.remove(account_key);
        self.healthy_calls.insert(account_key.to_string(), 0);
        self.in_flight_suspect.remove(account_key);
        self.in_flight_audit.remove(account_key);
        if clear_quarantine {
            self.quarantined_until.remove(account_key);
            self.soft_degrade_streaks.remove(account_key);
            self.clear_active_alert(account_key);
        }
        if was_low_reasoning_clean && !confirmed_degraded {
            self.last_low_reasoning_clean_at
                .insert(account_key.to_string(), checked_at);
        } else if confirmed_degraded {
            self.last_low_reasoning_clean_at.remove(account_key);
            self.clear_active_alert(account_key);
        }
        self.last_probed_at
            .entry(account_key.to_string())
            .and_modify(|prev| *prev = (*prev).max(checked_at))
            .or_insert(checked_at);
        self.waiters.remove(account_key).unwrap_or_default()
    }
}

pub(crate) fn spawn_proxy_sentinel(
    app: AppHandle,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<ProxySentinelDispatch>,
) {
    tauri::async_runtime::spawn(async move {
        while let Some(dispatch) = rx.recv().await {
            let obs = dispatch.observation;
            let (trigger, alerts_changed) = {
                let mut tracker = lock_sentinel_tracker();
                let before_ver = tracker.alerts_version;
                let trigger =
                    tracker.record_dispatch(&obs, dispatch.verification_tx, now_unix_seconds());
                (trigger, tracker.alerts_version != before_ver)
            };
            if alerts_changed {
                emit_sentinel_alerts(&app);
            }
            if let Some(trigger) = trigger {
                log::warn!(
                    "FINGERPRINT_SENTINEL action=trigger reason={:?} account={} model={} response_model={:?} effort={:?} reasoning_tokens={:?}",
                    trigger.reason,
                    trigger.account_key,
                    obs.model,
                    obs.response_model,
                    obs.reasoning_effort,
                    obs.reasoning_tokens
                );
                let app_clone = app.clone();
                tauri::async_runtime::spawn(async move {
                    run_sentinel_probe_for_account(app_clone, trigger).await;
                });
            }
        }
    });
}

struct SentinelProbeOutcome {
    confirmed_degraded: bool,
    clear_quarantine: bool,
    was_low_reasoning_clean: bool,
}

fn resolve_sentinel_target_models(
    trigger_model: &str,
    configured_models: &[String],
) -> (Vec<String>, bool) {
    let normalized = proxy_service::normalize_model_for_fingerprint(trigger_model);
    if !normalized.is_empty()
        && normalized != "unknown"
        && !normalized.starts_with("gpt-image-")
    {
        // 哨兵触发时优先定向单测实际触发异常/抽检的模型：
        // 1) 避免同步复检串行跑完多个模型而撞上 45 秒超时；
        // 2) 防止触发异常的模型不在 configured_models 首位时漏检或慢检。
        return (vec![normalized], true);
    }
    (configured_models.to_vec(), false)
}

async fn run_sentinel_probe_for_account(app: AppHandle, trigger: SentinelTrigger) {
    let outcome = run_sentinel_probe_inner(&app, &trigger).await;
    let (confirmed_degraded, clear_quarantine, was_low_reasoning_clean) = match &outcome {
        Ok(res) => (
            res.confirmed_degraded,
            res.clear_quarantine,
            res.was_low_reasoning_clean,
        ),
        Err(_) => (false, false, false),
    };
    sentinel_tracker_complete_probe(
        &trigger.account_key,
        now_unix_seconds(),
        confirmed_degraded,
        clear_quarantine,
        was_low_reasoning_clean,
    );
    emit_sentinel_alerts(&app);
    if let Err(err) = outcome {
        log::warn!(
            "FINGERPRINT_SENTINEL action=probe_failed account={} err={}",
            trigger.account_key,
            err
        );
    }
}

async fn run_sentinel_probe_inner(
    app: &AppHandle,
    trigger: &SentinelTrigger,
) -> Result<SentinelProbeOutcome, String> {
    detector()?;
    let account_key = trigger.account_key.as_str();
    let state = app.state::<AppState>();
    let (target, configured_models, fallback_models) = {
        let _guard = state.store_lock.lock().await;
        let store = load_store(app)?;
        let now = now_unix_seconds();
        let cooldown_secs = match trigger.reason {
            // 明牌模型失配仅防抖 60 秒，不被历史“正常”探针的 15 分钟冷却拦截。
            SentinelTriggerReason::ImmediateModelMismatch => SENTINEL_MISMATCH_DEBOUNCE_SECS,
            SentinelTriggerReason::SuspiciousLowReasoning => SENTINEL_COOLDOWN_SECS,
            SentinelTriggerReason::PeriodicAudit => SENTINEL_AUDIT_COOLDOWN_SECS,
        };
        if let Some(prev) = store.settings.account_fingerprints.get(account_key) {
            if now.saturating_sub(prev.checked_at) < cooldown_secs {
                let blocking = prev.has_blocking_degradation();
                // 冷却跳过未做真实复检，绝不可主动清空刚刚建立的隔离期！
                return Ok(SentinelProbeOutcome {
                    confirmed_degraded: blocking
                        || matches!(trigger.reason, SentinelTriggerReason::ImmediateModelMismatch),
                    clear_quarantine: false,
                    was_low_reasoning_clean: false,
                });
            }
        }
        let configured_models =
            normalize_fingerprint_probe_models(store.settings.fingerprint_probe_models);
        let fallback_models =
            normalize_fingerprint_fallback_models(store.settings.fingerprint_fallback_models);
        sync_runtime_fallback_models(&fallback_models);
        sync_runtime_conservative_pacing(store.settings.fingerprint_conservative_pacing);
        sync_runtime_five_hour_min_remaining_percent(
            store.settings.api_proxy_five_hour_min_remaining_percent,
        );
        let min_remaining = store.settings.api_proxy_five_hour_min_remaining_percent;
        let account = store.accounts.into_iter().find(|acc| {
            acc.account_key() == account_key
                && matches!(acc.source_kind, AccountSourceKind::Chatgpt)
                && acc.api_proxy_enabled
        });
        // 定期健康抽检遵守 5h 最低剩余额度红线，绝不消耗账号受保护的最后额度。
        let account = match account {
            Some(acc)
                if matches!(trigger.reason, SentinelTriggerReason::PeriodicAudit)
                    && quota_deferral_until_with_min_remaining(
                        acc.usage.as_ref(),
                        now,
                        min_remaining,
                    )
                    .is_some() =>
            {
                log::info!(
                    "FINGERPRINT_SENTINEL action=skip_audit_low_quota account={} min_remaining={}%",
                    account_key,
                    min_remaining
                );
                return Ok(SentinelProbeOutcome {
                    confirmed_degraded: false,
                    clear_quarantine: false,
                    was_low_reasoning_clean: false,
                });
            }
            other => other,
        };
        (account, configured_models, fallback_models)
    };
    let Some(account) = target else {
        return Ok(SentinelProbeOutcome {
            confirmed_degraded: false,
            clear_quarantine: true,
            was_low_reasoning_clean: false,
        });
    };

    let (target_models, is_targeted_single_model) =
        resolve_sentinel_target_models(&trigger.trigger_model, &configured_models);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(PROBE_ATTEMPT_TIMEOUT_SECS))
        .pool_max_idle_per_host(2)
        .build()
        .map_err(|e| format!("创建哨兵探测 HTTP 客户端失败: {e}"))?;

    let (_, summary) = probe_single_account(
        app,
        state.inner(),
        account,
        &target_models,
        &fallback_models,
        &client,
        Some("sentinel"),
    )
    .await;
    let (final_enabled, stored_summary) = persist_probe_outcome(
        app,
        state.inner(),
        account_key,
        &summary,
        is_targeted_single_model,
    )
    .await?;
    let _ = tray::refresh_usage_surfaces_snapshot(app);

    let probe_clean = summary.error.is_none();
    let confirmed_degraded = probe_clean && summary.has_blocking_degradation();
    let clear_quarantine = probe_clean && !confirmed_degraded && !summary.uncertain;
    let was_low_reasoning_clean = clear_quarantine
        && matches!(trigger.reason, SentinelTriggerReason::SuspiciousLowReasoning);

    let status = if summary.error.is_some() && !summary.degraded {
        "error"
    } else {
        "done"
    };
    let total = stored_summary.total_samples.max(1);
    emit_progress(
        app,
        AccountFingerprintProgressEvent {
            account_key: account_key.to_string(),
            status: status.to_string(),
            completed_samples: total,
            total_samples: total,
            message: summary.error.clone(),
            summary: Some(stored_summary),
            api_proxy_enabled: final_enabled,
            trigger: Some("sentinel".to_string()),
        },
    );
    Ok(SentinelProbeOutcome {
        confirmed_degraded,
        clear_quarantine,
        was_low_reasoning_clean,
    })
}

static RECOVERY_CYCLE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct RecoveryCycleGuard;
impl Drop for RecoveryCycleGuard {
    fn drop(&mut self) {
        RECOVERY_CYCLE_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn spawn_recovery_probes_if_due(app: AppHandle) {
    if RECOVERY_CYCLE_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let _guard = RecoveryCycleGuard;
        let state = app.state::<AppState>();
        if let Err(err) = run_due_recovery_probes_internal(&app, state.inner()).await {
            log::warn!("FINGERPRINT_RECOVERY action=cycle_failed err={}", err);
        }
    });
}

async fn run_due_recovery_probes_internal(
    app: &AppHandle,
    state: &AppState,
) -> Result<(), String> {
    detector()?;
    let now = now_unix_seconds();

    let (due_targets, target_models, fallback_models, conservative_pacing) = {
        let _guard = state.store_lock.lock().await;
        let mut store = load_store(app)?;
        let conservative_pacing = store.settings.fingerprint_conservative_pacing;
        let min_remaining_percent = store.settings.api_proxy_five_hour_min_remaining_percent;
        sync_runtime_conservative_pacing(conservative_pacing);
        sync_runtime_five_hour_min_remaining_percent(min_remaining_percent);
        if !store.settings.fingerprint_auto_recovery_enabled {
            return Ok(());
        }
        let global_spacing = if conservative_pacing {
            RECOVERY_GLOBAL_SPACING_CONSERVATIVE_SECS
        } else {
            RECOVERY_GLOBAL_SPACING_STANDARD_SECS
        };
        let last_global = LAST_RECOVERY_PROBE_FINISHED_AT.load(Ordering::SeqCst);
        if last_global > 0 && now.saturating_sub(last_global) < global_spacing {
            return Ok(());
        }
        let mut store_dirty = false;
        let mut due_candidates: Vec<(i64, StoredAccount)> = Vec::new();
        let target_models =
            normalize_fingerprint_probe_models(store.settings.fingerprint_probe_models.clone());
        let fallback_models =
            normalize_fingerprint_fallback_models(store.settings.fingerprint_fallback_models.clone());
        sync_runtime_fallback_models(&fallback_models);
        let tracked_keys: Vec<String> = store
            .settings
            .account_fingerprints
            .iter()
            .filter(|(_, fp)| fp.auto_disabled_by_fingerprint)
            .map(|(k, _)| k.clone())
            .collect();

        for account_key in tracked_keys {
            let matching: Vec<StoredAccount> = store
                .accounts
                .iter()
                .filter(|acc| acc.account_key() == account_key)
                .cloned()
                .collect();
            if matching.is_empty() {
                continue;
            }
            if matching.iter().all(|acc| acc.api_proxy_enabled) {
                if let Some(fp) = store.settings.account_fingerprints.get_mut(&account_key) {
                    clear_recovery_schedule(fp);
                    store_dirty = true;
                }
                continue;
            }
            let Some(rep) = matching
                .iter()
                .find(|acc| matches!(acc.source_kind, AccountSourceKind::Chatgpt) && !acc.api_proxy_enabled)
                .cloned()
            else {
                continue;
            };
            let Some(summary) = store.settings.account_fingerprints.get(&account_key).cloned()
            else {
                continue;
            };

            match recovery_probe_due_with_pacing_and_floor(
                &rep,
                &summary,
                now,
                conservative_pacing,
                min_remaining_percent,
            ) {
                RecoveryEligibility::Due => {
                    let sort_ts = summary.next_recovery_at.unwrap_or(summary.checked_at);
                    due_candidates.push((sort_ts, rep));
                }
                RecoveryEligibility::DeferUntil(defer_until) => {
                    if summary
                        .next_recovery_at
                        .is_none_or(|prev| defer_until > prev)
                    {
                        if let Some(fp) = store.settings.account_fingerprints.get_mut(&account_key) {
                            fp.next_recovery_at = Some(defer_until);
                            store_dirty = true;
                        }
                    }
                }
                RecoveryEligibility::Skip | RecoveryEligibility::Wait => {}
            }
        }

        if store_dirty {
            save_store(app, &store)?;
        }

        due_candidates.sort_by_key(|(ts, acc)| (*ts, acc.account_key()));
        (
            due_candidates
                .into_iter()
                .map(|(_, acc)| acc)
                .collect::<Vec<_>>(),
            target_models,
            fallback_models,
            conservative_pacing,
        )
    };

    if due_targets.is_empty() {
        return Ok(());
    }

    let mut chosen: Option<StoredAccount> = None;
    for candidate in due_targets {
        let key = candidate.account_key();
        let mut tracker = lock_sentinel_tracker();
        if !tracker.is_in_flight(&key) {
            tracker.in_flight_suspect.insert(key);
            chosen = Some(candidate);
            break;
        }
    }
    let Some(account) = chosen else {
        return Ok(());
    };
    let account_key = account.account_key();

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(PROBE_ATTEMPT_TIMEOUT_SECS))
        .pool_max_idle_per_host(2)
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            sentinel_tracker_complete_probe(&account_key, now_unix_seconds(), false, false, false);
            return Err(format!("创建指纹恢复探测 HTTP 客户端失败: {err}"));
        }
    };

    let mut probed = 0usize;
    if probed < RECOVERY_MAX_PROBES_PER_CYCLE {
        probed += 1;
        let _ = probed;
        log::info!(
            "FINGERPRINT_RECOVERY action=start account={}",
            account_key
        );
        let (_, summary) = probe_single_account_with_pacing(
            app,
            state,
            account,
            &target_models,
            &fallback_models,
            &client,
            Some("recovery"),
            conservative_pacing,
        )
        .await;
        LAST_RECOVERY_PROBE_FINISHED_AT.store(now_unix_seconds(), Ordering::SeqCst);
        let persist_res = persist_probe_outcome(app, state, &account_key, &summary, false).await;
        let probe_clean = summary.error.is_none();
        let confirmed_degraded = probe_clean && summary.has_blocking_degradation();
        sentinel_tracker_complete_probe(
            &account_key,
            summary.checked_at,
            confirmed_degraded,
            probe_clean && !summary.uncertain,
            false,
        );
        let (final_enabled, stored_summary) = persist_res?;
        let _ = tray::refresh_usage_surfaces_snapshot(app);
        log::info!(
            "FINGERPRINT_RECOVERY action=done account={} degraded={} enabled={:?} next_recovery_at={:?}",
            account_key,
            stored_summary.degraded,
            final_enabled,
            stored_summary.next_recovery_at
        );

        let status = if summary.error.is_some() && !summary.degraded {
            "error"
        } else {
            "done"
        };
        let total = stored_summary.total_samples.max(1);
        emit_progress(
            app,
            AccountFingerprintProgressEvent {
                account_key,
                status: status.to_string(),
                completed_samples: total,
                total_samples: total,
                message: summary.error.clone(),
                summary: Some(stored_summary),
                api_proxy_enabled: final_enabled,
                trigger: Some("recovery".to_string()),
            },
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCT2_R1_SAMPLES: [(&str, usize); 3] = [
        ("247, 83, 319, 46, 172, 294, 11, 208, 135, 351, 64, 226, 157, 302, 91, 18, 273, 340, 119, 185, 332, 53, 214, 98, 261, 7, 146, 308, 177, 235, 124, 289, 39, 354, 163, 76, 221, 14, 297, 108, 193, 31, 267, 142, 325, 59, 201, 87, 248, 16, 281, 113, 344, 68, 230, 151, 5, 316, 179, 94, 42, 255, 129, 337, 196, 22, 284, 73, 218, 160, 305, 101, 49, 242, 188, 353, 132, 26, 270, 81, 166, 321, 57, 211, 6, 293, 145, 234, 104, 349, 89, 276, 181, 35, 312, 121, 203, 66, 250, 154, 328, 13, 224, 97, 287, 174, 44, 339, 115, 259, 71, 199, 346, 138, 24, 265, 182, 309, 52, 217, 149, 334, 85, 237, 9, 291, 168, 106, 320, 62, 278, 127, 47, 205, 355, 158, 33, 244, 92, 301, 191, 56, 263, 117, 342, 79, 228, 4, 286, 153, 103, 327, 176, 28, 252, 140, 314, 69, 210, 86, 239, 12, 298, 162, 48, 331, 123, 280, 197, 74, 347, 134, 223, 37, 304, 96, 256, 171, 20, 318, 61, 187, 274, 111, 329, 45, 231, 150, 8, 295, 213, 82, 341, 156, 29, 266, 120, 307, 194, 54, 285, 17, 233, 99, 352, 144, 67, 260, 183, 322, 109, 246, 41, 290, 164, 3, 336, 202, 77, 225, 152, 311, 93, 271, 36, 198, 348, 126, 58, 240, 324, 178, 15, 254, 102, 283, 147, 70, 216, 333, 32, 190, 300, 84, 262, 137, 21, 229, 345, 165, 277, 114, 51, 206, 317, 88, 249, 180, 10, 296, 143, 335, 63, 219, 27, 288, 170, 107, 350, 236, 75, 253, 130, 310, 43, 195, 269, 118, 323, 2, 204, 95, 282, 155, 38, 343, 227, 65, 299, 173, 25, 241, 112, 326, 186, 55, 275, 139, 212, 80, 306, 161, 23", 303),
        ("247, 63, 319, 108, 14, 286, 175, 92, 331, 46, 201, 129, 354, 77, 218, 163, 28, 294, 117, 340, 56, 182, 309, 85, 226, 151, 7, 273, 194, 39, 322, 136, 98, 251, 67, 305, 142, 21, 233, 178, 347, 113, 264, 49, 188, 316, 81, 205, 159, 34, 281, 124, 352, 96, 240, 11, 302, 173, 58, 215, 138, 327, 72, 269, 43, 197, 335, 104, 253, 17, 166, 290, 121, 344, 89, 229, 61, 311, 148, 24, 276, 185, 52, 333, 109, 208, 3, 257, 154, 296, 79, 234, 131, 350, 42, 181, 320, 95, 261, 13, 203, 145, 287, 68, 172, 37, 313, 119, 246, 84, 355, 222, 54, 284, 161, 9, 238, 102, 337, 193, 268, 126, 47, 304, 156, 213, 75, 341, 19, 231, 178, 298, 112, 65, 325, 140, 249, 87, 16, 206, 332, 123, 279, 50, 191, 308, 73, 244, 132, 26, 292, 169, 348, 106, 221, 59, 267, 150, 31, 314, 83, 236, 174, 353, 115, 288, 44, 199, 258, 12, 329, 147, 91, 211, 301, 66, 183, 277, 38, 243, 118, 346, 157, 5, 224, 99, 310, 71, 260, 137, 23, 295, 162, 339, 55, 202, 283, 111, 248, 80, 318, 143, 29, 230, 97, 271, 186, 350, 62, 216, 153, 306, 8, 252, 127, 334, 177, 41, 289, 103, 241, 69, 323, 195, 15, 266, 120, 343, 88, 209, 158, 297, 232, 53, 180, 315, 134, 25, 274, 101, 345, 164, 76, 255, 33, 219, 300, 146, 93, 282, 207, 18, 330, 114, 263, 171, 48, 237, 125, 307, 190, 64, 351, 228, 280, 139, 2, 198, 324, 86, 250, 167, 110, 293, 57, 214, 342, 155, 30, 270, 204, 82, 317, 133, 245, 10, 291, 176, 336, 122, 70, 259, 187, 45, 225, 303, 149, 278, 94, 35, 321, 212, 116, 254, 60, 196, 349, 160, 27, 239, 285, 107, 262, 74, 184, 312, 141, 6, 227, 338, 100, 272, 51, 200, 326, 165, 90, 235", 328),
        ("217, 43, 308, 126, 7, 274, 159, 332, 85, 191, 54, 346, 112, 263, 19, 228, 301, 67, 143, 320, 178, 31, 249, 95, 354, 138, 206, 73, 287, 164, 12, 235, 104, 319, 48, 183, 271, 151, 339, 82, 293, 24, 196, 117, 257, 61, 325, 146, 9, 211, 168, 352, 39, 282, 123, 76, 244, 17, 310, 202, 98, 267, 145, 334, 52, 221, 181, 3, 298, 114, 253, 69, 327, 132, 22, 286, 174, 93, 341, 238, 57, 208, 149, 316, 35, 261, 187, 106, 348, 80, 230, 14, 303, 162, 45, 279, 119, 337, 198, 64, 155, 291, 28, 216, 101, 350, 242, 71, 184, 314, 47, 269, 136, 6, 225, 322, 89, 172, 255, 109, 343, 58, 193, 277, 34, 152, 307, 125, 233, 16, 284, 97, 330, 204, 41, 166, 251, 78, 355, 142, 218, 26, 295, 111, 264, 53, 177, 324, 90, 239, 130, 347, 65, 200, 11, 288, 157, 305, 84, 223, 49, 273, 118, 336, 190, 32, 246, 102, 313, 170, 75, 259, 20, 329, 140, 214, 92, 283, 162, 37, 299, 121, 234, 8, 345, 180, 63, 268, 147, 315, 55, 207, 99, 276, 25, 154, 340, 227, 113, 289, 72, 195, 321, 46, 250, 134, 18, 304, 86, 241, 173, 353, 60, 212, 128, 280, 40, 186, 333, 105, 258, 5, 144, 296, 79, 220, 167, 311, 51, 237, 94, 349, 122, 266, 30, 201, 156, 318, 68, 247, 110, 281, 44, 194, 326, 83, 229, 13, 165, 302, 139, 270, 56, 210, 96, 342, 175, 23, 254, 115, 292, 70, 188, 335, 38, 224, 150, 262, 88, 317, 10, 205, 133, 278, 59, 243, 171, 351, 100, 29, 232, 160, 309, 77, 199, 344, 42, 256, 120, 285, 66, 215, 148, 331, 21", 295),
    ];

    const ACCT8_R1_SAMPLES: [(&str, usize); 3] = [
        ("247, 19, 318, 74, 156, 291, 43, 225, 107, 352, 68, 184, 13, 276, 331, 96, 204, 51, 142, 263, 8, 347, 121, 238, 59, 312, 177, 35, 269, 89, 214, 153, 326, 22, 198, 344, 116, 281, 63, 235, 302, 47, 171, 309, 134, 257, 77, 349, 162, 28, 193, 86, 244, 11, 333, 148, 219, 55, 287, 101, 327, 39, 173, 252, 5, 316, 129, 221, 66, 274, 98, 345, 182, 30, 262, 118, 206, 337, 72, 159, 285, 24, 190, 354, 109, 233, 48, 299, 137, 81, 172, 315, 61, 246, 14, 226, 340, 103, 279, 157, 36, 288, 201, 123, 348, 87, 164, 308, 53, 237, 319, 26, 145, 271, 94, 332, 188, 7, 258, 215, 112, 302, 41, 196, 328, 75, 249, 131, 343, 18, 224, 57, 286, 120, 310, 92, 169, 334, 45, 203, 83, 278, 151, 346, 32, 217, 138, 267, 99, 175, 6, 242, 314, 114, 231, 65, 289, 160, 350, 127, 212, 52, 327, 136, 293, 80, 185, 241, 17, 306, 122, 254, 70, 339, 147, 272, 29, 198, 105, 317, 58, 229, 341, 93, 161, 283, 37, 240, 126, 355, 216, 49, 273, 10, 187, 325, 108, 260, 143, 304, 90, 232, 67, 311, 176, 27, 248, 135, 342, 154, 223, 4, 294, 115, 280, 46, 165, 313, 102, 234, 338, 71, 192, 25, 266, 130, 307, 54, 218, 146, 88, 250, 330, 20, 179, 264, 113, 300, 34, 205, 319, 62, 228, 144, 91, 336, 156, 76, 270, 183, 12, 290, 110, 239, 333, 56, 170, 282, 100, 323, 42, 197, 247, 69, 155, 347, 216, 84, 275, 128, 178, 31, 309, 117, 243, 353, 50, 222, 139, 268, 104, 199, 73, 324, 163, 201, 286, 21, 181, 340, 289, 44, 132, 208, 95, 326, 60, 236", 298),
        ("247, 18, 319, 76, 142, 291, 53, 208, 334, 97, 11, 265, 184, 350, 61, 229, 128, 303, 44, 172, 286, 7, 156, 337, 89, 214, 24, 278, 115, 194, 326, 68, 251, 38, 147, 309, 102, 220, 5, 182, 271, 131, 346, 57, 236, 84, 163, 298, 31, 205, 119, 352, 73, 284, 16, 244, 190, 126, 315, 48, 207, 94, 333, 139, 267, 22, 177, 306, 81, 258, 63, 146, 320, 3, 231, 108, 273, 165, 349, 35, 201, 87, 292, 154, 12, 246, 328, 116, 59, 187, 275, 42, 223, 101, 317, 69, 134, 255, 8, 296, 158, 340, 27, 213, 122, 279, 49, 169, 308, 92, 234, 14, 263, 193, 326, 75, 219, 137, 354, 56, 181, 312, 29, 145, 270, 99, 238, 60, 330, 164, 21, 283, 114, 248, 304, 39, 202, 132, 345, 86, 216, 67, 289, 153, 10, 174, 321, 47, 260, 123, 338, 78, 226, 185, 52, 276, 109, 300, 33, 242, 117, 196, 314, 6, 161, 266, 88, 235, 348, 71, 204, 43, 125, 307, 159, 282, 36, 195, 98, 327, 15, 254, 188, 324, 65, 141, 278, 110, 232, 46, 293, 83, 136, 311, 9, 239, 171, 350, 58, 217, 104, 281, 26, 199, 329, 74, 168, 290, 121, 247, 41, 316, 127, 233, 180, 85, 344, 54, 269, 160, 222, 13, 297, 155, 318, 34, 243, 140, 228, 82, 335, 192, 107, 280, 62, 173, 305, 25, 252, 129, 191, 347, 79, 218, 4, 287, 130, 261, 103, 237, 166, 322, 50, 234, 306, 19, 249, 90, 175, 332, 118, 268, 37, 210, 86, 301, 23, 157, 225, 343, 72, 215, 135, 288, 30, 198, 113, 327, 64, 240, 106, 277, 162, 45, 294, 138, 170, 319, 80, 212, 35, 189, 272, 100, 325", 295),
        ("247, 18, 331, 92, 156, 4, 283, 119, 344, 61, 205, 137, 298, 73, 226, 11, 184, 315, 48\n\n102, 269, 34, 352, 167, 88, 241, 126, 7, 293, 54, 218, 145, 326, 79, 190, 3, 260, 114\n\n335, 28, 174, 249, 96, 312, 43, 221, 132, 350, 68, 155, 207, 15, 287, 109, 234, 57, 193\n\n81, 276, 122, 346, 39, 164, 299, 8, 216, 141, 327, 52, 186, 245, 117, 333, 71, 202, 24\n\n304, 91, 158, 12, 271, 129, 347, 63, 228, 104, 181, 316, 46, 239, 75, 290, 137, 21, 198\n\n351, 84, 166, 309, 31, 223, 112, 257, 5, 143, 295, 62, 178, 341, 97, 232, 19, 268, 120\n\n324, 49, 153, 278, 87, 200, 14, 337, 115, 242, 69, 306, 134, 189, 36, 264, 101, 220, 58\n\n285, 9, 176, 314, 44, 238, 127, 349, 77, 161, 292, 25, 203, 146, 332, 93, 214, 67, 247\n\n172, 328, 53, 260, 118, 301, 22, 183, 343, 89, 231, 108, 274, 40, 158, 315, 6, 196, 248\n\n64, 289, 135, 350, 76, 225, 17, 307, 154, 99, 236, 279, 33, 185, 121, 342, 47, 263, 210\n\n26, 319, 145, 294, 83, 173, 11, 327, 138, 240, 55, 302, 190, 72, 217, 345, 107, 234, 160\n\n299, 38, 188, 316, 124, 252, 68, 27, 340, 95, 206, 131, 286, 16, 229, 357, 74, 165, 311\n\n58, 243, 113, 334, 20, 180, 270, 86, 147, 322, 45, 201, 136, 278, 10, 256, 169, 305, 37\n\n221, 98, 348, 152, 61, 291, 123, 175, 13, 237, 330, 70, 194, 282, 105, 318, 42, 227, 159\n\n344, 30, 187, 273, 116, 254, 82, 309, 144, 215, 50, 296, 66, 177, 339, 23, 128, 246, 103\n\n275, 90, 212, 35, 320, 140, 265, 59, 333, 110, 192, 280, 41, 204, 300, 78, 235, 100, 338", 304),
    ];

    #[test]
    fn detector_decodes_and_matches_real_normal_and_degraded_samples() {
        let det = detector().expect("load detector");
        assert!(
            det.models.iter().any(|model| model.id == "gpt-6.3-astra"),
            "updated detector bank should include gpt-6.3-astra"
        );

        let normal_inputs: Vec<OutputSample> = ACCT2_R1_SAMPLES
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        let normal = analyze_outputs(&normal_inputs, true).expect("analyze #2");
        assert_eq!(normal.decision, "scored");
        assert_eq!(normal.used_outputs, 3);
        let top = &normal.results[0];
        assert_eq!(top.model, "gpt-6-astra");
        assert_eq!(top.display_name, "gpt-6-astra/6.1-sol");
        assert!(top.score > 3.0, "unexpected normal score: {}", top.score);
        assert!(
            top.probability.unwrap() > 0.99,
            "unexpected normal probability: {:?}",
            top.probability
        );
        assert!(!is_model_degraded(
            "gpt-6.1-sol",
            &top.model,
            &top.display_name
        ));
        assert!(!is_model_degraded(
            "gpt-6.3-astra",
            "gpt-6.3-astra",
            "gpt-6.3-astra"
        ));
        assert!(!is_model_degraded(
            "gpt-6.3-astra-2026-12-11",
            "gpt-6.3-astra",
            "gpt-6.3-astra"
        ));
        assert!(is_model_degraded(
            "gpt-6.3-astra",
            "gpt-6.2-astra",
            "gpt-6.2-astra"
        ));
        assert!(is_model_degraded(
            "gpt-6.3-astra",
            "gpt-5.6-luna",
            "gpt-5.6-luna"
        ));
        assert!(!is_model_degraded(
            "gpt-6.2-sol",
            "gpt-6.2-sol",
            "gpt-6.2-sol"
        ));
        assert!(is_model_degraded(
            "gpt-6.2-sol",
            "gpt-5.6-luna",
            "gpt-5.6-luna"
        ));
        assert!(!is_model_degraded(
            "gpt-6.2-astra",
            "gpt-6.2-astra",
            "gpt-6.2-astra"
        ));
        assert!(is_model_degraded(
            "gpt-6.2-astra",
            "gpt-6-sol",
            "gpt-6-sol"
        ));
        assert!(!is_model_degraded(
            "gpt-5.6-sol",
            "gpt-5.6-sol",
            "gpt-5.6-sol"
        ));

        let degraded_inputs: Vec<OutputSample> = ACCT8_R1_SAMPLES
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        let degraded = analyze_outputs(&degraded_inputs, true).expect("analyze #8");
        assert_eq!(degraded.decision, "scored");
        let top_deg = &degraded.results[0];
        assert_eq!(top_deg.model, "gpt-5.6-luna");
        assert!(
            top_deg.score > 4.0,
            "unexpected degraded score: {}",
            top_deg.score
        );
        assert!(
            top_deg.probability.unwrap() > 0.999,
            "unexpected degraded probability: {:?}",
            top_deg.probability
        );
        assert!(is_model_degraded(
            "gpt-6.1-sol",
            &top_deg.model,
            &top_deg.display_name
        ));
    }

    #[test]
    fn model_options_and_short_tags_cover_gpt_6_3() {
        assert_eq!(short_model_tag("gpt-6.3-astra"), "6.3astra");
        assert_eq!(short_model_tag("gpt-6.2-sol"), "6.2sol");
        assert_eq!(short_model_tag("gpt-6-astra/6.1-sol"), "6.1sol");
        assert_eq!(short_model_tag("gpt-5.5"), "5.5");

        let options = list_fingerprint_probe_model_options_internal().expect("list options");
        assert!(options.len() >= 10);
        assert_eq!(options[0].id, "gpt-6.3-astra");
        assert!(options[0].in_detector_bank);
        assert!(options.iter().any(|opt| opt.id == "gpt-6.2-sol" && opt.in_detector_bank));
        assert!(!options.iter().any(|opt| opt.id.starts_with("gpt-image-")));
    }

    #[test]
    fn generates_distinct_challenge_lengths() {
        let challenges = generate_challenges(3);
        assert_eq!(challenges.len(), 3);
        assert_ne!(challenges[0].expected_count, challenges[1].expected_count);
        assert_ne!(challenges[1].expected_count, challenges[2].expected_count);
        assert!(challenges
            .iter()
            .all(|c| (292..=332).contains(&c.expected_count) && !c.prompt.is_empty()));
    }

    #[test]
    fn failed_reprobe_preserves_previous_detected_model_and_formats_quota_limit() {
        let msg = format_upstream_error(
            "上游拒绝 HTTP 429",
            r#"{"error":{"type":"usage_limit_reached","message":"The usage limit has been reached"}}"#,
        );
        assert!(msg.contains("usage_limit_reached"));

        let prev_sol = ModelFingerprintProbe {
            target_model: "gpt-6.2-sol".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: Some(0.9999),
            score: Some(4.5),
            runner_up_model: Some("gpt-6-luna".to_string()),
            runner_up_score: Some(2.2),
            margin: Some(2.3),
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(12350),
            error: None,
        };
        let prev = AccountFingerprintSummary {
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            target_model: "6.2sol/6.2astra".to_string(),
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: Some(0.9999),
            score: Some(4.5),
            runner_up_model: Some("gpt-6-luna".to_string()),
            runner_up_score: Some(2.2),
            valid_samples: 6,
            total_samples: 6,
            ttft_ms: Some(12350),
            checked_at: 1795079244,
            error: None,
            probes: Vec::new(),
            sol: Some(prev_sol.clone()),
            astra: Some(ModelFingerprintProbe {
                target_model: "gpt-6.2-astra".to_string(),
                ..prev_sol
            }),
            auto_disabled_by_fingerprint: false,
            auto_disabled_at: None,
            recovery_attempts: 0,
            next_recovery_at: None,
            last_recovery_attempt_at: None,
            disabled_window_reset_at: None,
            last_reenabled_at: None,
        };
        let next_err = error_summary(
            &["gpt-6.2-sol".to_string(), "gpt-6.2-astra".to_string()],
            0,
            None,
            msg.clone(),
        );
        let merged = merge_fingerprint_summary(Some(&prev), &next_err);
        assert!(merged.degraded);
        assert_eq!(merged.detected_model, "gpt-5.6-luna");
        assert_eq!(merged.probes.len(), 2);
        assert_eq!(merged.probes[0].detected_model, "gpt-5.6-luna");
        assert_eq!(merged.probes[1].detected_model, "gpt-5.6-luna");
        assert_eq!(merged.error.as_deref(), Some(msg.as_str()));

        // Reprobing a completely different model that fails still preserves prior valid verdict.
        let different_model_err = error_summary(&["gpt-6.3-astra".to_string()], 0, None, msg.clone());
        let merged_diff = merge_fingerprint_summary(Some(&prev), &different_model_err);
        assert!(merged_diff.degraded);
        assert_eq!(merged_diff.detected_model, "gpt-5.6-luna");
        assert_eq!(merged_diff.error.as_deref(), Some(msg.as_str()));
    }

    #[test]
    fn adaptive_two_sample_fast_path_accepts_clear_real_pairs_and_rejects_incomplete() {
        let normal_two: Vec<OutputSample> = ACCT2_R1_SAMPLES[..2]
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        assert!(should_early_accept_two_samples(&normal_two));

        let degraded_two: Vec<OutputSample> = ACCT8_R1_SAMPLES[..2]
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        assert!(should_early_accept_two_samples(&degraded_two));

        let one_empty = vec![
            normal_two[0].clone(),
            OutputSample {
                text: String::new(),
                expected_count: 300,
            },
        ];
        assert!(!should_early_accept_two_samples(&one_empty));
        assert!(!should_early_accept_two_samples(&normal_two[..1]));
    }

    #[test]
    fn skipped_trailing_probes_replace_stale_previous_probe_and_compose_cleanly() {
        let prev_first = ModelFingerprintProbe {
            target_model: "gpt-6.3-astra".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: false,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-6.3-astra".to_string(),
            detected_model_id: "gpt-6.3-astra".to_string(),
            confidence: Some(0.99),
            score: Some(3.8),
            runner_up_model: None,
            runner_up_score: None,
            margin: None,
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(2100),
            error: None,
        };
        let prev = compose_account_summary(vec![
            prev_first.clone(),
            ModelFingerprintProbe {
                target_model: "gpt-6.2-sol".to_string(),
                detected_model: "gpt-6.2-sol".to_string(),
                detected_model_id: "gpt-6.2-sol".to_string(),
                ..prev_first
            },
        ]);
        assert_eq!(prev.target_model, "6.3astra/6.2sol");
        assert_eq!(prev.detected_model, "gpt-6.3-astra / gpt-6.2-sol");

        let next_first = ModelFingerprintProbe {
            target_model: "gpt-6.3-astra".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: None,
            score: Some(4.4),
            runner_up_model: Some("gpt-6-luna".to_string()),
            runner_up_score: Some(1.9),
            margin: Some(2.5),
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 2,
            total_samples: 2,
            ttft_ms: Some(1800),
            error: None,
        };
        let early_stop_summary = compose_account_summary(vec![
            next_first.clone(),
            skipped_model_probe("gpt-6.2-sol"),
        ]);
        assert!(early_stop_summary.degraded);
        assert_eq!(early_stop_summary.detected_model, "gpt-5.6-luna");
        assert_eq!(early_stop_summary.total_samples, 2);
        assert_eq!(early_stop_summary.valid_samples, 2);

        let merged = merge_fingerprint_summary(Some(&prev), &early_stop_summary);
        assert!(merged.degraded);
        assert_eq!(merged.detected_model, "gpt-5.6-luna");
        assert_eq!(merged.probes.len(), 2);
        assert!(merged.probes[1].skipped);
        assert_eq!(merged.probes[1].total_samples, 0);

        // Single configured model keeps full model id as target_model.
        let single_summary = compose_account_summary(vec![next_first]);
        assert_eq!(single_summary.target_model, "gpt-6.3-astra");
        assert_eq!(single_summary.probes.len(), 1);
    }

    #[test]
    fn confidence_gate_and_fallback_models_prevent_false_disabling() {
        assert_eq!(PROBE_REASONING_EFFORT, "low");

        // Close 6.3 vs 6.2 margin (~50% / 69% confidence) must NOT be treated as confident degradation.
        let low_conf_top = ModelScore {
            model: "gpt-6.2-astra".to_string(),
            display_name: "gpt-6.2-astra".to_string(),
            score: 3.108,
            probability: Some(0.5004),
        };
        let low_conf_ru = ModelScore {
            model: "gpt-6.2-sol".to_string(),
            display_name: "gpt-6.2-sol".to_string(),
            score: 3.075,
            probability: Some(0.49),
        };
        assert!(!is_verdict_confident(&low_conf_top, Some(&low_conf_ru)));

        let borderline_top = ModelScore {
            model: "gpt-6.2-astra".to_string(),
            display_name: "gpt-6.2-astra".to_string(),
            score: 3.178,
            probability: Some(0.694),
        };
        let borderline_ru = ModelScore {
            model: "gpt-6.2-sol".to_string(),
            display_name: "gpt-6.2-sol".to_string(),
            score: 2.897,
            probability: Some(0.28),
        };
        assert!(!is_verdict_confident(&borderline_top, Some(&borderline_ru)));

        // High-confidence / wide-margin verdicts pass both calibrated (n=3) and uncalibrated (n=5) gates.
        let clear_top = ModelScore {
            model: "gpt-5.6-luna".to_string(),
            display_name: "gpt-5.6-luna".to_string(),
            score: 4.55,
            probability: Some(0.9999),
        };
        let clear_ru = ModelScore {
            model: "gpt-6-luna".to_string(),
            display_name: "gpt-6-luna".to_string(),
            score: 2.10,
            probability: Some(0.0001),
        };
        assert!(is_verdict_confident(&clear_top, Some(&clear_ru)));
        let extra_sample_clear = ModelScore {
            probability: None,
            ..clear_top.clone()
        };
        assert!(is_verdict_confident(&extra_sample_clear, Some(&clear_ru)));
        let extra_sample_close = ModelScore {
            score: 3.30,
            probability: None,
            ..low_conf_top.clone()
        };
        assert!(!is_verdict_confident(&extra_sample_close, Some(&low_conf_ru)));

        // Fallback model matching.
        let fallbacks = vec!["gpt-6.2-astra".to_string(), "gpt-6.1-sol".to_string()];
        assert!(is_fallback_model("gpt-6.2-astra", &fallbacks));
        assert!(is_fallback_model("gpt-6-astra", &fallbacks));
        assert!(!is_fallback_model("gpt-5.6-luna", &fallbacks));
        assert!(!is_fallback_model("gpt-6.2-astra", &[]));

        // Degraded into an allowed fallback model must NOT block/disable the account.
        let fallback_probe = ModelFingerprintProbe {
            target_model: "gpt-6.3-astra".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: true,
            uncertain: false,
            fallback_matched: true,
            skipped: false,
            detected_model: "gpt-6.2-astra".to_string(),
            detected_model_id: "gpt-6.2-astra".to_string(),
            confidence: Some(0.95),
            score: Some(3.75),
            runner_up_model: Some("gpt-6.3-astra".to_string()),
            runner_up_score: Some(3.05),
            margin: Some(0.70),
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(1200),
            error: None,
        };
        let normal_second = ModelFingerprintProbe {
            target_model: "gpt-6.2-sol".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: false,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-6.2-sol".to_string(),
            detected_model_id: "gpt-6.2-sol".to_string(),
            confidence: Some(0.99),
            score: Some(3.6),
            runner_up_model: None,
            runner_up_score: None,
            margin: None,
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(1100),
            error: None,
        };
        let fallback_summary = compose_account_summary(vec![fallback_probe.clone(), normal_second]);
        assert!(fallback_summary.degraded);
        assert!(fallback_summary.fallback_matched);
        assert!(!fallback_summary.has_blocking_degradation());

        // If another probe degrades to a non-fallback model, account MUST be blocked.
        let blocking_second = ModelFingerprintProbe {
            target_model: "gpt-6.2-sol".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: Some(0.999),
            score: Some(4.5),
            runner_up_model: None,
            runner_up_score: None,
            margin: None,
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(900),
            error: None,
        };
        let mixed_summary = compose_account_summary(vec![fallback_probe, blocking_second]);
        assert!(mixed_summary.degraded);
        assert!(!mixed_summary.fallback_matched);
        assert!(mixed_summary.has_blocking_degradation());

        // Uncertain probe does not set degraded or block.
        let uncertain_probe = ModelFingerprintProbe {
            target_model: "gpt-6.3-astra".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: false,
            uncertain: true,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-6.2-astra".to_string(),
            detected_model_id: "gpt-6.2-astra".to_string(),
            confidence: Some(0.55),
            score: Some(3.1),
            runner_up_model: Some("gpt-6.2-sol".to_string()),
            runner_up_score: Some(3.05),
            margin: Some(0.05),
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 5,
            total_samples: 5,
            ttft_ms: Some(1500),
            error: None,
        };
        let uncertain_summary = compose_account_summary(vec![uncertain_probe]);
        assert!(!uncertain_summary.degraded);
        assert!(uncertain_summary.uncertain);
        assert!(!uncertain_summary.has_blocking_degradation());
    }

    #[test]
    fn sentinel_tracker_triggers_on_consecutive_low_reasoning_and_respects_cooldown() {
        let mut tracker = SentinelTracker::default();
        let make_obs = |model: &str, effort: Option<&str>, reasoning_tokens: Option<i64>| {
            ProxySentinelObservation {
                account_key: "user@example.com|acc1".to_string(),
                model: model.to_string(),
                response_model: None,
                reasoning_effort: effort.map(str::to_string),
                input_tokens: Some(1600),
                cached_input_tokens: None,
                output_tokens: Some(180),
                reasoning_tokens,
            }
        };

        // Low effort or mini model must never advance the streak.
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("low"), Some(0)), 100),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-5.6-luna", Some("xhigh"), Some(0)), 101),
            None
        );

        // Two suspicious heavy calls build streak without triggering yet; a healthy call resets it.
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(4)), 102),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("high"), Some(0)), 103),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(240)), 104),
            None
        );

        // Three consecutive suspicious heavy calls trigger once.
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)), 200),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(8)), 201),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-astra", Some("xhigh"), Some(0)), 202),
            Some("user@example.com|acc1".to_string())
        );

        // While in_flight or inside 15-minute cooldown, additional anomalies do not retrigger.
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)), 210),
            None
        );
        tracker.mark_probe_completed("user@example.com|acc1", 215, false, true, false);
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)), 300),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)), 301),
            None
        );
        assert_eq!(
            tracker.record_observation(&make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)), 302),
            None
        );

        // After cooldown expires, three consecutive anomalies trigger again.
        let after_cooldown = 215 + SENTINEL_COOLDOWN_SECS + 10;
        assert_eq!(
            tracker.record_observation(
                &make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)),
                after_cooldown
            ),
            None
        );
        assert_eq!(
            tracker.record_observation(
                &make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)),
                after_cooldown + 1
            ),
            None
        );
        assert_eq!(
            tracker.record_observation(
                &make_obs("gpt-6.2-sol", Some("xhigh"), Some(0)),
                after_cooldown + 2
            ),
            Some("user@example.com|acc1".to_string())
        );
    }

    #[test]
    fn sentinel_tracker_supports_max_ultra_mismatch_and_periodic_audit() {
        let mut tracker = SentinelTracker::default();
        let make_obs = |acc: &str,
                        model: &str,
                        response_model: Option<&str>,
                        effort: Option<&str>,
                        reasoning_tokens: Option<i64>| ProxySentinelObservation {
            account_key: acc.to_string(),
            model: model.to_string(),
            response_model: response_model.map(str::to_string),
            reasoning_effort: effort.map(str::to_string),
            input_tokens: Some(1600),
            cached_input_tokens: None,
            output_tokens: Some(180),
            reasoning_tokens,
        };

        // max and ultra efforts count toward heavy-reasoning streak.
        assert_eq!(
            tracker.record_observation(
                &make_obs("acc-ultra", "gpt-6.2-astra", None, Some("max"), Some(0)),
                100
            ),
            None
        );
        assert_eq!(
            tracker.record_observation(
                &make_obs("acc-ultra", "gpt-6.2-astra", None, Some("ultra"), Some(4)),
                101
            ),
            None
        );
        assert_eq!(
            tracker.record_observation(
                &make_obs("acc-ultra", "gpt-6.2-astra", None, Some("max"), Some(8)),
                102
            ),
            Some("acc-ultra".to_string())
        );

        // Response model mismatch triggers immediately even on low effort; dated snapshot on 6.1-sol does not false-positive.
        assert!(!proxy_service::is_upstream_response_model_degraded(
            "gpt-6.1-sol",
            "gpt-6.1-sol-2026-11-01"
        ));
        assert!(proxy_service::is_upstream_response_model_degraded(
            "gpt-6.2-sol",
            "gpt-6.1-sol"
        ));
        assert_eq!(
            tracker.record_observation(
                &make_obs(
                    "acc-mismatch",
                    "gpt-6.1-sol",
                    Some("gpt-6.1-sol-2026-11-01"),
                    Some("low"),
                    Some(0)
                ),
                200
            ),
            None
        );
        assert_eq!(
            tracker.record_observation(
                &make_obs(
                    "acc-mismatch",
                    "gpt-6.2-sol",
                    Some("gpt-4o"),
                    Some("low"),
                    Some(0)
                ),
                201
            ),
            Some("acc-mismatch".to_string())
        );
        assert!(tracker.is_temporarily_deprioritized("acc-mismatch", 205));

        // Periodic audit triggers after audit interval healthy heavy calls, without deprioritizing.
        let audit_interval = if is_conservative_pacing_enabled() {
            SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL_CONSERVATIVE
        } else {
            SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL
        };
        for i in 0..(audit_interval - 1) {
            assert_eq!(
                tracker.record_observation(
                    &make_obs("acc-audit", "gpt-6.2-sol", Some("gpt-6.2-sol"), Some("ultra"), Some(240)),
                    300 + i as i64
                ),
                None
            );
        }
        assert_eq!(
            tracker.record_observation(
                &make_obs("acc-audit", "gpt-6.2-sol", Some("gpt-6.2-sol"), Some("max"), Some(240)),
                360
            ),
            Some("acc-audit".to_string())
        );
        // Periodic audit MUST NOT deprioritize a healthy account while in flight.
        assert!(!tracker.is_temporarily_deprioritized("acc-audit", 345));
    }

    #[test]
    fn sentinel_waiter_receives_probe_verdict_and_deprioritizes_suspect() {
        let mut tracker = SentinelTracker::default();
        let make_obs = |reasoning_tokens: i64| ProxySentinelObservation {
            account_key: "suspect@example.com|acc".to_string(),
            model: "gpt-6.2-sol".to_string(),
            response_model: Some("gpt-6.2-sol".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(1500),
            cached_input_tokens: None,
            output_tokens: Some(150),
            reasoning_tokens: Some(reasoning_tokens),
        };

        let (tx1, mut rx1) = oneshot::channel();
        assert_eq!(tracker.record_dispatch(&make_obs(0), Some(tx1), 100), None);
        assert_eq!(rx1.try_recv().unwrap(), false);
        assert!(!tracker.is_temporarily_deprioritized("suspect@example.com|acc", 100));

        let (tx2, mut rx2) = oneshot::channel();
        assert_eq!(tracker.record_dispatch(&make_obs(0), Some(tx2), 101), None);
        assert_eq!(rx2.try_recv().unwrap(), false);

        let (tx3, mut rx3) = oneshot::channel();
        assert_eq!(
            tracker
                .record_dispatch(&make_obs(0), Some(tx3), 102)
                .map(|t| t.account_key),
            Some("suspect@example.com|acc".to_string())
        );
        // Triggering call waits for probe completion; concurrent calls see temporary deprioritization.
        assert!(matches!(
            rx3.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert!(tracker.is_temporarily_deprioritized("suspect@example.com|acc", 105));

        let waiters =
            tracker.mark_probe_completed("suspect@example.com|acc", 110, true, true, false);
        for w in waiters {
            let _ = w.send(true);
        }
        assert_eq!(rx3.try_recv().unwrap(), true);
        assert!(!tracker.is_temporarily_deprioritized("suspect@example.com|acc", 110));
    }

    #[test]
    fn recovery_schedule_respects_backoff_quota_limits_and_window_resets() {
        let mut account = StoredAccount {
            id: "a1".to_string(),
            label: "acc".to_string(),
            source_kind: AccountSourceKind::Chatgpt,
            principal_id: Some("user@example.com".to_string()),
            email: Some("user@example.com".to_string()),
            account_id: "acc-1".to_string(),
            plan_type: Some("plus".to_string()),
            auth_json: json!({}),
            api_base_url: None,
            api_key: None,
            model_name: None,
            balance_text: None,
            profile_auth_path: None,
            profile_config_path: None,
            profile_auth_ready: true,
            profile_config_ready: true,
            profile_integrity_error: None,
            profile_last_validated_at: None,
            profile_last_validation_error: None,
            added_at: 100,
            updated_at: 100,
            usage: None,
            usage_error: None,
            auth_refresh_blocked: false,
            auth_refresh_error: None,
            api_proxy_enabled: false,
        };
        let mut summary = AccountFingerprintSummary {
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            target_model: "6.3astra/6.2sol".to_string(),
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: Some(0.99),
            score: Some(4.2),
            runner_up_model: None,
            runner_up_score: None,
            valid_samples: 2,
            total_samples: 2,
            ttft_ms: Some(1500),
            checked_at: 10_000,
            error: None,
            probes: Vec::new(),
            sol: None,
            astra: None,
            auto_disabled_by_fingerprint: true,
            auto_disabled_at: Some(10_000),
            recovery_attempts: 0,
            next_recovery_at: Some(compute_next_recovery_at(10_000, 0, None)),
            last_recovery_attempt_at: Some(10_000),
            disabled_window_reset_at: None,
            last_reenabled_at: None,
        };

        assert_eq!(summary.next_recovery_at, Some(10_000 + 3600));
        assert_eq!(
            compute_next_recovery_at(10_000, 1, None),
            10_000 + 2 * 3600
        );
        assert_eq!(
            compute_next_recovery_at(10_000, 99, None),
            10_000 + 12 * 3600
        );
        assert_eq!(
            recovery_probe_due(&account, &summary, 11_000),
            RecoveryEligibility::Wait
        );
        assert_eq!(
            recovery_probe_due(&account, &summary, 13_600),
            RecoveryEligibility::Due
        );

        // Fresh 5h window reset unlocks an early recovery check once minimum interval has elapsed.
        account.usage = Some(UsageSnapshot {
            fetched_at: 11_600,
            plan_type: Some("plus".to_string()),
            five_hour: Some(UsageWindow {
                used_percent: 5.0,
                window_seconds: 18_000,
                reset_at: Some(11_500 + 18_000),
            }),
            one_week: None,
            credits: None,
            reset_credits: None,
        });
        assert_eq!(
            recovery_probe_due(&account, &summary, 11_600),
            RecoveryEligibility::Due
        );

        // High 5h quota (>=90%) defers probing until after reset_at + lead margin.
        account.usage.as_mut().unwrap().five_hour = Some(UsageWindow {
            used_percent: 92.0,
            window_seconds: 18_000,
            reset_at: Some(20_000),
        });
        assert_eq!(
            recovery_probe_due(&account, &summary, 15_000),
            RecoveryEligibility::DeferUntil(20_000 + RECOVERY_WINDOW_RESET_LEAD_SECS)
        );

        // Manual disable (auto_disabled_by_fingerprint=false) or auth failure must always skip.
        summary.auto_disabled_by_fingerprint = false;
        assert_eq!(
            recovery_probe_due(&account, &summary, 99_999),
            RecoveryEligibility::Skip
        );
        summary.auto_disabled_by_fingerprint = true;
        account.usage = None;
        account.usage_error = Some("401 Unauthorized: token_revoked".to_string());
        assert_eq!(
            recovery_probe_due(&account, &summary, 99_999),
            RecoveryEligibility::Skip
        );
    }

    #[test]
    fn fingerprint_bank_cache_packaging_validation_and_zstd_limits_work() {
        // Safe chunk filenames reject path traversal / absolute / empty names.
        assert!(is_safe_chunk_filename("shared_detector.bin.zst.000"));
        assert!(is_safe_chunk_filename("shared_detector.bin.zst"));
        assert!(!is_safe_chunk_filename(""));
        assert!(!is_safe_chunk_filename("../secret.bin"));
        assert!(!is_safe_chunk_filename("sub/chunk.bin"));
        assert!(!is_safe_chunk_filename("chunk?x=1"));

        // Timestamp comparison handles RFC3339 ordering reliably.
        assert_eq!(
            compare_built_at("2026-12-15T00:00:00Z", "2026-12-14T11:57:33.071Z"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_built_at("2026-12-14T11:57:33.071Z", "2026-12-14T11:57:33.071Z"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            compare_built_at("2026-12-13T11:57:33.071Z", "2026-12-14T11:57:33.071Z"),
            std::cmp::Ordering::Less
        );

        // Cache pack/unpack round-trips cleanly and rejects truncated/empty payloads.
        let packed = pack_bank_cache(b"{\"built_at\":\"2026-12-14\"}", b"DETECTOR").expect("pack");
        let (bundle, det) = unpack_bank_cache(&packed).expect("unpack");
        assert_eq!(bundle, b"{\"built_at\":\"2026-12-14\"}");
        assert_eq!(det, b"DETECTOR");
        assert!(unpack_bank_cache(&packed[..3]).is_none());
        assert!(unpack_bank_cache(&pack_bank_cache(b"abc", b"").unwrap()).is_none());

        // Bounded zstd decompression works and enforces max_bytes ceiling.
        let raw_payload = vec![b'A'; 4096];
        let compressed = zstd::stream::encode_all(Cursor::new(&raw_payload), 1).expect("compress");
        assert_eq!(
            decompress_zstd_bounded(&compressed, 8192).expect("decompress ok"),
            raw_payload
        );
        assert!(decompress_zstd_bounded(&compressed, 1024).is_err());

        // Atomic cache write + load_cached_bank_if_newer ignores corrupt or same-age bundled cache.
        let temp_dir = std::env::temp_dir().join(format!("ct-fp-bank-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).expect("create temp dir");
        let cache_path = fingerprint_bank_cache_path(&temp_dir);

        // Corrupt cache does not error out startup.
        fs::write(&cache_path, b"corrupt").expect("write corrupt");
        assert_eq!(load_cached_bank_if_newer(&temp_dir).expect("ignore corrupt"), false);

        // Same-timestamp bundled cache is valid but NOT adopted as newer.
        write_bank_cache_atomically(&cache_path, BANK_META_JSON.as_bytes(), DETECTOR_BYTES)
            .expect("atomic write");
        assert_eq!(
            load_cached_bank_if_newer(&temp_dir).expect("same timestamp not newer"),
            false
        );

        let status = get_fingerprint_bank_status_internal().expect("bank status");
        assert!(status.model_count >= 50);
        assert!(status.gpt_model_count >= 10);
        assert_eq!(status.detector_sha256, sha256_hex(DETECTOR_BYTES));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn analyze_outputs_handles_failed_extra_samples_and_calibrates_on_three_valid() {
        let valid_two: Vec<OutputSample> = ACCT2_R1_SAMPLES[..2]
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        let valid_three: Vec<OutputSample> = ACCT2_R1_SAMPLES
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        let empty = OutputSample {
            text: String::new(),
            expected_count: 300,
        };

        // 4 total samples with 2 valid + 2 empty must still return partial (not unscorable).
        let four_with_two_valid = vec![
            valid_two[0].clone(),
            valid_two[1].clone(),
            empty.clone(),
            empty.clone(),
        ];
        let partial = analyze_outputs(&four_with_two_valid, true).expect("analyze 2/4");
        assert_eq!(partial.decision, "partial");
        assert_eq!(partial.used_outputs, 2);
        assert!(!partial.results.is_empty());
        assert!(partial.results[0].probability.is_none());

        // 4 total samples with 3 valid + 1 empty must return scored WITH calibrated probability.
        let four_with_three_valid = vec![
            valid_three[0].clone(),
            valid_three[1].clone(),
            valid_three[2].clone(),
            empty,
        ];
        let scored = analyze_outputs(&four_with_three_valid, true).expect("analyze 3/4");
        assert_eq!(scored.decision, "scored");
        assert_eq!(scored.used_outputs, 3);
        assert!(scored.results[0].probability.is_some());
    }

    #[test]
    fn unbanked_target_and_mixed_routing_and_normal_uncertainty_are_detected() {
        // Unbanked custom target model: same-generation neighbor returns None (uncertain/reference),
        // while explicit lower-tier model still flags Some(true).
        assert_eq!(
            evaluate_model_degradation("gpt-6.4-astra", "gpt-6.3-astra", "gpt-6.3-astra", false),
            None
        );
        assert_eq!(
            evaluate_model_degradation("gpt-6.4-astra", "gpt-5.6-luna", "gpt-5.6-luna", false),
            Some(true)
        );
        assert_eq!(
            evaluate_model_degradation("gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-astra", true),
            Some(true)
        );

        // Mixed A/B routing: 2 normal (ACCT2 = 6.1-sol) + 1 degraded (ACCT8 = 5.6-luna).
        let mixed_samples = vec![
            OutputSample {
                text: ACCT2_R1_SAMPLES[0].0.to_string(),
                expected_count: ACCT2_R1_SAMPLES[0].1,
            },
            OutputSample {
                text: ACCT2_R1_SAMPLES[1].0.to_string(),
                expected_count: ACCT2_R1_SAMPLES[1].1,
            },
            OutputSample {
                text: ACCT8_R1_SAMPLES[0].0.to_string(),
                expected_count: ACCT8_R1_SAMPLES[0].1,
            },
        ];
        assert!(detect_mixed_sample_routing("gpt-6.1-sol", &mixed_samples, true));

        // Mixed 2-sample pair must NOT pass 2-sample fast path.
        let mixed_pair = vec![mixed_samples[0].clone(), mixed_samples[2].clone()];
        assert!(!should_early_accept_two_samples_for_target("gpt-6.1-sol", &mixed_pair));

        // Pure normal samples are NOT mixed routing.
        let pure_normal: Vec<OutputSample> = ACCT2_R1_SAMPLES
            .iter()
            .map(|(text, expected_count)| OutputSample {
                text: (*text).to_string(),
                expected_count: *expected_count,
            })
            .collect();
        assert!(!detect_mixed_sample_routing("gpt-6.1-sol", &pure_normal, true));

        // Normal verdict with narrow margin against a degraded runner-up is marked uncertain.
        let shaky_normal = ModelScore {
            model: "gpt-6.3-astra".to_string(),
            display_name: "gpt-6.3-astra".to_string(),
            score: 3.10,
            probability: Some(0.55),
        };
        let close_degraded_ru = ModelScore {
            model: "gpt-6.2-astra".to_string(),
            display_name: "gpt-6.2-astra".to_string(),
            score: 2.95,
            probability: Some(0.40),
        };
        assert!(is_normal_verdict_uncertain(
            "gpt-6.3-astra",
            &shaky_normal,
            Some(&close_degraded_ru),
            false
        ));
    }

    #[test]
    fn partial_error_merge_and_targeted_sentinel_merge_and_fallback_reconciliation_work() {
        let degraded_astra = ModelFingerprintProbe {
            target_model: "gpt-6.3-astra".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-6.2-astra".to_string(),
            detected_model_id: "gpt-6.2-astra".to_string(),
            confidence: Some(0.96),
            score: Some(3.9),
            runner_up_model: Some("gpt-6.3-astra".to_string()),
            runner_up_score: Some(2.9),
            margin: Some(1.0),
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(1200),
            error: None,
        };
        let clean_sol = ModelFingerprintProbe {
            target_model: "gpt-6.2-sol".to_string(),
            effort: PROBE_REASONING_EFFORT.to_string(),
            degraded: false,
            uncertain: false,
            fallback_matched: false,
            skipped: false,
            detected_model: "gpt-6.2-sol".to_string(),
            detected_model_id: "gpt-6.2-sol".to_string(),
            confidence: Some(0.99),
            score: Some(4.0),
            runner_up_model: None,
            runner_up_score: None,
            margin: None,
            upstream_response_model: None,
            hard_mismatch: false,
            mixed_routing: false,
            valid_samples: 3,
            total_samples: 3,
            ttft_ms: Some(1100),
            error: None,
        };

        let prev = compose_account_summary(vec![degraded_astra.clone(), clean_sol.clone()]);
        assert!(prev.has_blocking_degradation());

        // Partial failure: model 1 errors, model 2 is clean -> merged summary MUST keep degraded=true
        // and MUST NOT allow auto re-enable!
        let next_partial_err = compose_account_summary(vec![
            error_model_probe("gpt-6.3-astra", 0, 3, None, "timeout".to_string()),
            clean_sol.clone(),
        ]);
        let merged = merge_fingerprint_summary(Some(&prev), &next_partial_err);
        assert!(merged.degraded);
        assert!(merged.has_blocking_degradation());
        assert!(!can_reenable_from_probe(&next_partial_err, &merged));

        // Targeted sentinel probe on only gpt-6.2-sol preserves untouched gpt-6.3-astra verdict.
        let single_sol = compose_account_summary(vec![clean_sol.clone()]);
        let merged_targeted = merge_fingerprint_summary_with_mode(Some(&prev), &single_sol, true);
        assert_eq!(merged_targeted.probes.len(), 2);
        assert!(merged_targeted.degraded);
        assert!(merged_targeted.has_blocking_degradation());
        assert!(!can_reenable_from_probe(&single_sol, &merged_targeted));

        // Fallback reconciliation: adding gpt-6.2-astra to fallback allowlist immediately re-enables
        // auto-disabled account; removing it re-disables the account.
        let account = StoredAccount {
            id: "acc-fb-1".to_string(),
            label: "fb@example.com".to_string(),
            source_kind: AccountSourceKind::Chatgpt,
            principal_id: Some("fb@example.com".to_string()),
            email: Some("fb@example.com".to_string()),
            account_id: "acc-fb-1".to_string(),
            plan_type: Some("plus".to_string()),
            auth_json: json!({}),
            api_base_url: None,
            api_key: None,
            model_name: None,
            balance_text: None,
            profile_auth_path: None,
            profile_config_path: None,
            profile_auth_ready: true,
            profile_config_ready: true,
            profile_integrity_error: None,
            profile_last_validated_at: None,
            profile_last_validation_error: None,
            added_at: 100,
            updated_at: 100,
            usage: None,
            usage_error: None,
            auth_refresh_blocked: false,
            auth_refresh_error: None,
            api_proxy_enabled: false,
        };
        let key = account.account_key();
        let mut stored_degraded = prev;
        stored_degraded.auto_disabled_by_fingerprint = true;
        stored_degraded.auto_disabled_at = Some(1000);
        stored_degraded.next_recovery_at = Some(4600);

        let mut store = AccountsStore::default();
        store.accounts.push(account);
        store
            .settings
            .account_fingerprints
            .insert(key.clone(), stored_degraded);
        store.settings.fingerprint_fallback_models = vec!["gpt-6.2-astra".to_string()];

        let changed = reconcile_fingerprints_with_fallback_models(&mut store);
        assert_eq!(changed, vec![key.clone()]);
        assert!(store.accounts[0].api_proxy_enabled);
        let after_add = store.settings.account_fingerprints.get(&key).unwrap();
        assert!(after_add.degraded);
        assert!(after_add.fallback_matched);
        assert!(!after_add.auto_disabled_by_fingerprint);
        assert!(after_add.next_recovery_at.is_none());

        // Removing fallback model re-disables the previously fallback-only account.
        store.settings.fingerprint_fallback_models.clear();
        let changed_removed = reconcile_fingerprints_with_fallback_models(&mut store);
        assert_eq!(changed_removed, vec![key.clone()]);
        assert!(!store.accounts[0].api_proxy_enabled);
        let after_remove = store.settings.account_fingerprints.get(&key).unwrap();
        assert!(after_remove.degraded);
        assert!(!after_remove.fallback_matched);
        assert!(after_remove.auto_disabled_by_fingerprint);
        assert!(after_remove.next_recovery_at.is_some());
    }

    #[test]
    fn sentinel_cached_tokens_fallback_mismatch_debounce_and_effort_quarantine_work() {
        let mut tracker = SentinelTracker::default();

        // High cached_input + short output tool-call is suppressed (Ignored) to prevent false positives.
        let cached_tool_call = ProxySentinelObservation {
            account_key: "cached@example.com|acc".to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("high".to_string()),
            input_tokens: Some(12_000),
            cached_input_tokens: Some(11_850),
            output_tokens: Some(72),
            reasoning_tokens: Some(0),
        };
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(&cached_tool_call, &[]),
            SentinelVerdict::Ignored
        );

        // Same cached_input but long output (>= 120 tokens) with 0 reasoning IS still suspicious.
        let cached_long_output = ProxySentinelObservation {
            output_tokens: Some(260),
            ..cached_tool_call
        };
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(&cached_long_output, &[]),
            SentinelVerdict::SuspiciousLowReasoning
        );

        // Response model in fallback allowlist must NOT trigger ImmediateModelMismatch.
        let fallback_mismatch = ProxySentinelObservation {
            account_key: "fb@example.com|acc".to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.2-astra".to_string()),
            reasoning_effort: Some("low".to_string()),
            input_tokens: Some(500),
            cached_input_tokens: None,
            output_tokens: Some(50),
            reasoning_tokens: Some(0),
        };
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(
                &fallback_mismatch,
                &["gpt-6.2-astra".to_string()]
            ),
            SentinelVerdict::Ignored
        );
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(&fallback_mismatch, &[]),
            SentinelVerdict::ImmediateModelMismatch
        );

        // ImmediateModelMismatch bypasses 15m healthy probe cooldown and uses 60s debounce.
        let key = "deb@example.com|acc";
        tracker.mark_probe_completed(key, 1000, false, true, false);
        let mismatch_obs = ProxySentinelObservation {
            account_key: key.to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-4o".to_string()),
            reasoning_effort: Some("low".to_string()),
            input_tokens: Some(500),
            cached_input_tokens: None,
            output_tokens: Some(50),
            reasoning_tokens: Some(0),
        };
        // Only 10s after healthy probe -> ImmediateModelMismatch STILL triggers!
        let trig = tracker.record_dispatch_with_fallbacks(&mismatch_obs, &[], None, 1010);
        assert_eq!(
            trig.as_ref().map(|t| t.reason),
            Some(SentinelTriggerReason::ImmediateModelMismatch)
        );
        tracker.mark_probe_completed(key, 1015, false, true, false);
        // Within 60s debounce -> does not re-probe yet, still quarantines.
        assert!(tracker
            .record_dispatch_with_fallbacks(&mismatch_obs, &[], None, 1040)
            .is_none());
        assert!(tracker.is_temporarily_deprioritized(key, 1045));
        // After 60s debounce -> triggers again.
        assert!(tracker
            .record_dispatch_with_fallbacks(&mismatch_obs, &[], None, 1080)
            .is_some());

        // Effort-tier mismatch protection: if low-effort probe returned clean after a SuspiciousLowReasoning
        // streak, a second streak within 30m quarantines directly without spawning an endless probe loop.
        let effort_key = "effort@example.com|acc";
        let low_reason_obs = ProxySentinelObservation {
            account_key: effort_key.to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(2000),
            cached_input_tokens: Some(0),
            output_tokens: Some(250),
            reasoning_tokens: Some(0),
        };
        assert!(tracker
            .record_dispatch_with_fallbacks(&low_reason_obs, &[], None, 2000)
            .is_none());
        assert!(tracker
            .record_dispatch_with_fallbacks(&low_reason_obs, &[], None, 2001)
            .is_none());
        assert_eq!(
            tracker
                .record_dispatch_with_fallbacks(&low_reason_obs, &[], None, 2002)
                .map(|t| t.reason),
            Some(SentinelTriggerReason::SuspiciousLowReasoning)
        );
        // Low-effort probe completes clean (`was_low_reasoning_clean = true`).
        tracker.mark_probe_completed(effort_key, 2010, false, true, true);
        // After 15m probe cooldown (still inside 30m effort mismatch window), 3 more low-reasoning calls
        // quarantine directly without launching another probe.
        let t2 = 2010 + SENTINEL_COOLDOWN_SECS + 5;
        assert!(tracker
            .record_dispatch_with_fallbacks(&low_reason_obs, &[], None, t2)
            .is_none());
        assert!(tracker
            .record_dispatch_with_fallbacks(&low_reason_obs, &[], None, t2 + 1)
            .is_none());
        let (tx, mut rx) = oneshot::channel();
        assert!(tracker
            .record_dispatch_with_fallbacks(&low_reason_obs, &[], Some(tx), t2 + 2)
            .is_none());
        assert_eq!(rx.try_recv().unwrap(), true);
        assert!(tracker.is_temporarily_deprioritized(effort_key, t2 + 10));
    }

    #[test]
    fn recovery_storm_fix_idle_window_protection_and_disabled_reset_tracking_work() {
        let mut account = StoredAccount {
            id: "a-storm".to_string(),
            label: "storm".to_string(),
            source_kind: AccountSourceKind::Chatgpt,
            principal_id: Some("storm@example.com".to_string()),
            email: Some("storm@example.com".to_string()),
            account_id: "acc-storm".to_string(),
            plan_type: Some("plus".to_string()),
            auth_json: json!({}),
            api_base_url: None,
            api_key: None,
            model_name: None,
            balance_text: None,
            profile_auth_path: None,
            profile_config_path: None,
            profile_auth_ready: true,
            profile_config_ready: true,
            profile_integrity_error: None,
            profile_last_validated_at: None,
            profile_last_validation_error: None,
            added_at: 100,
            updated_at: 100,
            usage: Some(UsageSnapshot {
                fetched_at: 20_000,
                plan_type: Some("plus".to_string()),
                five_hour: Some(UsageWindow {
                    used_percent: 5.0,
                    window_seconds: 18_000,
                    reset_at: Some(15_000 + 18_000),
                }),
                one_week: None,
                credits: None,
                reset_credits: None,
            }),
            usage_error: None,
            auth_refresh_blocked: false,
            auth_refresh_error: None,
            api_proxy_enabled: false,
        };

        // 1) Transient network error preserved old checked_at=10_000 (before window_started_at=15_000),
        //    but last_recovery_attempt_at=20_000 and next_recovery_at=21_800 (+30m) with error=Some(...).
        //    It MUST Wait and NOT re-trigger 60s later!
        let mut summary = AccountFingerprintSummary {
            degraded: true,
            uncertain: false,
            fallback_matched: false,
            target_model: "gpt-6.3-astra".to_string(),
            detected_model: "gpt-5.6-luna".to_string(),
            detected_model_id: "gpt-5.6-luna".to_string(),
            confidence: Some(0.99),
            score: Some(4.5),
            runner_up_model: None,
            runner_up_score: None,
            valid_samples: 2,
            total_samples: 2,
            ttft_ms: Some(1200),
            checked_at: 10_000,
            error: Some("tcp connect error".to_string()),
            probes: Vec::new(),
            sol: None,
            astra: None,
            auto_disabled_by_fingerprint: true,
            auto_disabled_at: Some(10_000),
            recovery_attempts: 1,
            next_recovery_at: Some(21_800),
            last_recovery_attempt_at: Some(20_000),
            disabled_window_reset_at: Some(14_000),
            last_reenabled_at: None,
        };
        assert_eq!(
            recovery_probe_due_with_pacing(&account, &summary, 20_060, false),
            RecoveryEligibility::Wait
        );
        assert_eq!(
            recovery_probe_due_with_pacing(&account, &summary, 20_060, true),
            RecoveryEligibility::Wait
        );

        // 2) Stored disabled_window_reset_at unlocks early recovery when usage API returns reset_at=None
        //    (and no transient error is active).
        summary.error = None;
        summary.last_recovery_attempt_at = Some(10_000);
        summary.next_recovery_at = Some(50_000);
        account.usage.as_mut().unwrap().five_hour = Some(UsageWindow {
            used_percent: 3.0,
            window_seconds: 18_000,
            reset_at: None,
        });
        assert_eq!(
            recovery_probe_due_with_pacing(&account, &summary, 14_100, false),
            RecoveryEligibility::Due
        );

        // 3) Conservative pacing uses 2h -> 4h -> 8h -> 12h -> 24h backoff and avoids waking up
        //    an idle 0% 5h window until 6 hours have elapsed.
        assert_eq!(
            compute_next_recovery_at_with_pacing(10_000, 0, None, true, 0),
            10_000 + 2 * 3600
        );
        assert_eq!(
            compute_next_recovery_at_with_pacing(10_000, 4, None, true, 0),
            10_000 + 24 * 3600
        );
        account.usage.as_mut().unwrap().five_hour = Some(UsageWindow {
            used_percent: 0.0,
            window_seconds: 18_000,
            reset_at: None,
        });
        summary.next_recovery_at = Some(10_000 + 2 * 3600);
        assert_eq!(
            recovery_probe_due_with_pacing(&account, &summary, 10_000 + 3 * 3600, true),
            RecoveryEligibility::Wait
        );
        assert_eq!(
            recovery_probe_due_with_pacing(&account, &summary, 10_000 + 6 * 3600, true),
            RecoveryEligibility::Due
        );
    }

    #[test]
    fn sentinel_persistent_mode_avoids_false_low_reasoning_and_keeps_periodic_audit() {
        let mut tracker = SentinelTracker::default();
        let now = 50_000;

        // Seed 2 suspicious xhigh calls (streak = 2, just under threshold 3).
        let xhigh_low = ProxySentinelObservation {
            account_key: "acc_persist".to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(1200),
            cached_input_tokens: Some(0),
            output_tokens: Some(120),
            reasoning_tokens: Some(0),
        };
        assert!(tracker.record_dispatch_with_fallbacks(&xhigh_low, &[], None, now).is_none());
        assert!(tracker.record_dispatch_with_fallbacks(&xhigh_low, &[], None, now + 1).is_none());
        assert_eq!(tracker.streaks.get("acc_persist").copied(), Some(2));

        // Persistent mode (wire "disabled") with reasoning_tokens=0 and real output:
        // must NOT trigger SuspiciousLowReasoning and must NOT clear the active xhigh streak.
        let persistent_low = ProxySentinelObservation {
            account_key: "acc_persist".to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("disabled".to_string()),
            input_tokens: Some(1000),
            cached_input_tokens: Some(0),
            output_tokens: Some(120),
            reasoning_tokens: Some(0),
        };
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(&persistent_low, &[]),
            SentinelVerdict::PassiveTraffic
        );
        assert!(tracker
            .record_dispatch_with_fallbacks(&persistent_low, &[], None, now + 2)
            .is_none());
        assert_eq!(tracker.streaks.get("acc_persist").copied(), Some(2));
        assert_eq!(tracker.healthy_calls.get("acc_persist").copied(), Some(1));

        // Periodic audit still fires after enough Persistent-mode calls so silent degradation is caught.
        let audit_interval = if is_conservative_pacing_enabled() {
            SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL_CONSERVATIVE
        } else {
            SENTINEL_AUDIT_HEALTHY_CALL_INTERVAL
        };
        let mut audit_trigger = None;
        for step in 2..=audit_interval {
            audit_trigger = tracker.record_dispatch_with_fallbacks(
                &persistent_low,
                &[],
                None,
                now + 10 + step as i64,
            );
        }
        assert_eq!(
            audit_trigger.map(|t| t.reason),
            Some(SentinelTriggerReason::PeriodicAudit)
        );

        // Hard model mismatch still triggers immediately even in Persistent mode.
        let persistent_mismatch = ProxySentinelObservation {
            response_model: Some("gpt-5.6-luna".to_string()),
            ..persistent_low
        };
        assert_eq!(
            classify_sentinel_observation_with_fallbacks(&persistent_mismatch, &[]),
            SentinelVerdict::ImmediateModelMismatch
        );
    }

    #[test]
    fn soft_degradation_baseline_quarantines_without_probes_and_clears_on_recovery() {
        let mut tracker = SentinelTracker::default();
        let peer_key = "peer@example.com|peer";
        let target_key = "target@example.com|target";
        let now = 50_000;

        // 1) Seed healthy pool peer baseline (~600 reasoning tokens on gpt-6.3-astra xhigh).
        for step in 0..6 {
            let obs = ProxySentinelObservation {
                account_key: peer_key.to_string(),
                model: "gpt-6.3-astra".to_string(),
                response_model: Some("gpt-6.3-astra".to_string()),
                reasoning_effort: Some("xhigh".to_string()),
                input_tokens: Some(4_000),
                cached_input_tokens: Some(500),
                output_tokens: Some(450),
                reasoning_tokens: Some(560 + step * 20),
            };
            assert!(tracker
                .record_dispatch_with_fallbacks(&obs, &[], None, now + step)
                .is_none());
        }

        // 2) Short cached tool-call turns on target account MUST NOT trigger false positives.
        for step in 0..6 {
            let cached_tool = ProxySentinelObservation {
                account_key: target_key.to_string(),
                model: "gpt-6.3-astra".to_string(),
                response_model: Some("gpt-6.3-astra".to_string()),
                reasoning_effort: Some("xhigh".to_string()),
                input_tokens: Some(2_000),
                cached_input_tokens: Some(1_900),
                output_tokens: Some(180),
                reasoning_tokens: Some(32),
            };
            assert!(tracker
                .record_dispatch_with_fallbacks(&cached_tool, &[], None, now + 100 + step)
                .is_none());
        }
        assert!(!tracker.is_temporarily_deprioritized(target_key, now + 110));

        // 3) Four consecutive substantive long-context turns with collapsed thinking (36..44 tok vs ~610 baseline,
        //    output 500 tok => ratio < 0.20) MUST soft-quarantine for 30m with ZERO active probes!
        for step in 0..3 {
            let drop_obs = ProxySentinelObservation {
                account_key: target_key.to_string(),
                model: "gpt-6.3-astra".to_string(),
                response_model: Some("gpt-6.3-astra".to_string()),
                reasoning_effort: Some("xhigh".to_string()),
                input_tokens: Some(42_000),
                cached_input_tokens: Some(10_000),
                output_tokens: Some(500),
                reasoning_tokens: Some(36 + step * 2),
            };
            assert!(tracker
                .record_dispatch_with_fallbacks(&drop_obs, &[], None, now + 200 + step)
                .is_none());
        }
        assert!(!tracker.is_temporarily_deprioritized(target_key, now + 205));

        let (tx, mut rx) = oneshot::channel();
        let fourth_drop = ProxySentinelObservation {
            account_key: target_key.to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(48_000),
            cached_input_tokens: Some(10_000),
            output_tokens: Some(520),
            reasoning_tokens: Some(42),
        };
        assert!(tracker
            .record_dispatch_with_fallbacks(&fourth_drop, &[], Some(tx), now + 210)
            .is_none());
        assert_eq!(rx.try_recv().unwrap(), true);
        assert!(tracker.is_temporarily_deprioritized(target_key, now + 210 + 1700));
        assert!(!tracker.is_temporarily_deprioritized(target_key, now + 210 + 1801));

        let alerts = tracker.active_alerts_snapshot(now + 215);
        let alert = alerts.get(target_key).expect("soft degrade alert recorded");
        assert_eq!(alert.kind, "long_context_soft_degraded");
        assert!(alert.long_context);
        assert_eq!(alert.strikes, 1);
        assert_eq!(alert.baseline_median_tokens, Some(610));
        assert_eq!(alert.observed_tokens, Some(39));

        // 4) A healthy substantive turn immediately clears the soft-degradation alert & quarantine.
        let healthy = ProxySentinelObservation {
            account_key: target_key.to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(5_000),
            cached_input_tokens: Some(1_000),
            output_tokens: Some(400),
            reasoning_tokens: Some(520),
        };
        assert!(tracker
            .record_dispatch_with_fallbacks(&healthy, &[], None, now + 250)
            .is_none());
        assert!(!tracker.is_temporarily_deprioritized(target_key, now + 251));
        assert!(tracker.active_alerts_snapshot(now + 251).is_empty());
    }

    #[test]
    fn effort_mismatch_escalates_backoff_and_background_probes_respect_five_hour_floor() {
        let mut tracker = SentinelTracker::default();
        let key = "effort-escalate@example.com|acc";
        let low_obs = ProxySentinelObservation {
            account_key: key.to_string(),
            model: "gpt-6.3-astra".to_string(),
            response_model: Some("gpt-6.3-astra".to_string()),
            reasoning_effort: Some("xhigh".to_string()),
            input_tokens: Some(3_000),
            cached_input_tokens: Some(0),
            output_tokens: Some(240),
            reasoning_tokens: Some(4),
        };
        // Pretend low-tier probe just came back clean at t=1000.
        tracker.mark_probe_completed(key, 1_000, false, true, true);

        // Strike 1 after cooldown (t = 1_000 + 15m + 10s): 15m quarantine.
        let t1 = 1_000 + SENTINEL_COOLDOWN_SECS + 10;
        for i in 0..3 {
            assert!(tracker
                .record_dispatch_with_fallbacks(&low_obs, &[], None, t1 + i)
                .is_none());
        }
        let alert1 = tracker
            .active_alerts_snapshot(t1 + 5)
            .remove(key)
            .expect("strike 1 alert");
        assert_eq!(alert1.kind, "effort_mismatch");
        assert_eq!(alert1.strikes, 1);
        assert_eq!(alert1.quarantined_until, t1 + 2 + 15 * 60);

        // Strike 2 still within 30m effort-mismatch window: escalates to 30m quarantine!
        let t2 = t1 + 60;
        for i in 0..3 {
            assert!(tracker
                .record_dispatch_with_fallbacks(&low_obs, &[], None, t2 + i)
                .is_none());
        }
        let alert2 = tracker
            .active_alerts_snapshot(t2 + 5)
            .remove(key)
            .expect("strike 2 alert");
        assert_eq!(alert2.strikes, 2);
        assert_eq!(alert2.quarantined_until, t2 + 2 + 30 * 60);

        // Background quota floor guard: 85% used is allowed with 0% floor (<90%),
        // deferred with 20% min remaining floor (cap 80%), and NOT deferred once reset_at <= now.
        let usage = UsageSnapshot {
            fetched_at: 2_000,
            plan_type: Some("plus".to_string()),
            five_hour: Some(UsageWindow {
                used_percent: 85.0,
                window_seconds: 18_000,
                reset_at: Some(5_000),
            }),
            one_week: None,
            credits: None,
            reset_credits: None,
        };
        assert_eq!(quota_deferral_until_with_min_remaining(Some(&usage), 2_100, 0.0), None);
        assert_eq!(
            quota_deferral_until_with_min_remaining(Some(&usage), 2_100, 20.0),
            Some(5_000 + RECOVERY_WINDOW_RESET_LEAD_SECS)
        );
        assert_eq!(
            quota_deferral_until_with_min_remaining(Some(&usage), 5_100, 20.0),
            None
        );
    }
}
