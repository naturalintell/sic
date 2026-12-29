//! Reads evaluation and analysis code (Python, notebooks) for the ways a score or a p-value gets inflated.
//! It joins statements that span lines and follows names from test data to scores to choices. It does not run anything.

use crate::finding::{Finding, Outcome, Severity};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

macro_rules! re {
    ($n:ident, $e:expr) => {
        static $n: LazyLock<Regex> = LazyLock::new(|| Regex::new($e).unwrap());
    };
}

/// One statement, however many lines it spans.
struct Line {
    indent: usize,
    code: String,
    raw: String,
    no: usize,
    cell: Option<usize>,
}

fn lines(src: &str, cell: Option<usize>, out: &mut Vec<Line>) {
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut no) = (0, 1);
    while i < c.len() {
        let mut indent = 0;
        while i < c.len() && matches!(c[i], ' ' | '\t') {
            indent += if c[i] == '\t' { 4 } else { 1 };
            i += 1;
        }
        let (start, mut code, mut depth) = (no, String::new(), 0i32);
        while i < c.len() {
            match c[i] {
                '#' => {
                    while i < c.len() && c[i] != '\n' {
                        i += 1;
                    }
                }
                '\n' => {
                    no += 1;
                    i += 1;
                    if depth <= 0 {
                        break;
                    }
                    if !code.ends_with(' ') {
                        code.push(' ');
                    }
                }
                '\\' if c.get(i + 1) == Some(&'\n') => {
                    no += 1;
                    i += 2;
                }
                q @ ('"' | '\'') => {
                    let triple = c.get(i + 1) == Some(&q) && c.get(i + 2) == Some(&q);
                    let n = if triple { 3 } else { 1 };
                    code.push(q);
                    i += n;
                    while i < c.len() {
                        if c[i] == '\\' {
                            code.push(c[i]);
                            if let Some(d) = c.get(i + 1) {
                                code.push(if *d == '\n' { ' ' } else { *d });
                                no += (*d == '\n') as usize;
                            }
                            i += 2;
                            continue;
                        }
                        if c[i] == q
                            && (!triple || (c.get(i + 1) == Some(&q) && c.get(i + 2) == Some(&q)))
                        {
                            i += n;
                            break;
                        }
                        if c[i] == '\n' {
                            if !triple {
                                break;
                            }
                            no += 1;
                            code.push(' ');
                        } else {
                            code.push(c[i]);
                        }
                        i += 1;
                    }
                    code.push(q);
                }
                x => {
                    depth +=
                        matches!(x, '(' | '[' | '{') as i32 - matches!(x, ')' | ']' | '}') as i32;
                    if !(x.is_whitespace() && code.ends_with(' ')) {
                        code.push(x);
                    }
                    i += 1;
                }
            }
        }
        let t = code.trim();
        // a bare string is a docstring
        if !t.is_empty() && !t.starts_with(['"', '\'']) {
            out.push(Line {
                indent,
                raw: t.to_string(),
                code: t.to_string(),
                no: start,
                cell,
            });
        }
    }
}

fn body(l: &[Line], i: usize) -> std::ops::Range<usize> {
    let mut j = i + 1;
    while j < l.len() && l[j].indent > l[i].indent {
        j += 1;
    }
    i + 1..j
}

// ------------------------------------------------------------------ names and flow
re!(IDENT, r"[A-Za-z_]\w*");
re!(
    ASSIGN,
    r"^([A-Za-z_][\w.\[\]'\x22, ()*:]*?)\s*(?::\s*[\w\[\]., ]+)?\s*(?:[-+*/|]?=)\s*([^=].*)$"
);
re!(
    APPEND,
    r"^(\w+)(?:\[[^\]]*\])*\.(?:append|extend|add|update|setdefault)\((.*)\)$"
);
re!(FOR, r"^(?:async\s+)?for\s+(.+?)\s+in\s+(.+):");
re!(
    QUOTED_TEST,
    r"['\x22](?:\w+[_/.-])?test(?:[_/.-]\w+)*['\x22]"
);

fn testy(id: &str) -> bool {
    let l = id.to_lowercase();
    if l.contains("train_test")
        || l.contains("mean_test")
        || l.contains("rank_test")
        || l.contains("std_test")
        || l.contains("ttest")
        || l.contains("latest")
        || l.contains("contest")
        || l.contains("fastest")
        || l.contains("greatest")
        || l.contains("pytest")
        || l.contains("unittest")
        || l.starts_with("test_that")
    {
        return false;
    }
    l.contains("test")
        || l.contains("holdout")
        || l.contains("heldout")
        || l.contains("held_out")
        || l.ends_with("_te")
        || matches!(l.as_str(), "te" | "xte" | "yte" | "xts" | "yts")
}
fn trainy(id: &str) -> bool {
    let l = id.to_lowercase();
    l.contains("train")
        || l.ends_with("_tr")
        || l.contains("fit_idx")
        || matches!(l.as_str(), "tr" | "xtr" | "ytr" | "trn")
}
fn valy(id: &str) -> bool {
    let l = id.to_lowercase();
    l.split('_').any(|p| {
        matches!(
            p,
            "val" | "dev" | "valid" | "validation" | "va" | "tune" | "cv" | "oof" | "inner"
        ) || p.starts_with("val") && !p.starts_with("value")
    })
}
/// Names in an expression, string contents excluded.
fn idents(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut keep = vec![true; b.len()];
    let mut i = 0;
    while i < b.len() {
        match quote {
            Some(q) => {
                keep[i] = false;
                if b[i] == b'\\' {
                    i += 1;
                    if i < b.len() {
                        keep[i] = false;
                    }
                } else if b[i] == q {
                    quote = None;
                }
            }
            None if b[i] == b'"' || b[i] == b'\'' => {
                quote = Some(b[i]);
                keep[i] = false;
            }
            None => {}
        }
        i += 1;
    }
    IDENT
        .find_iter(s)
        .filter(|m| keep[m.start()])
        .map(|m| m.as_str())
        .collect()
}
fn split_top(s: &str) -> Vec<&str> {
    let (mut d, mut q, mut a, mut v) = (0, None, 0, vec![]);
    for (i, c) in s.char_indices() {
        match (q, c) {
            (Some(x), _) if x == c => q = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => q = Some(c),
            (None, '(' | '[' | '{') => d += 1,
            (None, ')' | ']' | '}') => d -= 1,
            (None, ',') if d == 0 => {
                v.push(s[a..i].trim());
                a = i + 1;
            }
            _ => {}
        }
    }
    if !s[a..].trim().is_empty() {
        v.push(s[a..].trim());
    }
    v
}
/// (base name, right-hand side) for each target of an assignment or an append.
fn assigns(c: &str) -> Vec<(String, String)> {
    let base = |t: &str| {
        IDENT
            .find(t.trim_start_matches(['(', '*', '[']))
            .map(|m| {
                if m.as_str() == "self" {
                    t.trim().split(['[', ' ']).next().unwrap().to_string()
                } else {
                    m.as_str().to_string()
                }
            })
            .unwrap_or_default()
    };
    if let Some(m) = APPEND.captures(c) {
        return vec![(m[1].to_string(), m[2].to_string())];
    }
    if let Some(m) = FOR.captures(c) {
        return split_top(m[1].trim_matches(['(', ')']))
            .into_iter()
            .map(|t| (base(t), m[2].to_string()))
            .collect();
    }
    if [
        "if ", "elif ", "while ", "return ", "assert ", "for ", "with ", "def ", "class ",
        "print(", "import ", "from ",
    ]
    .iter()
    .any(|k| c.starts_with(k))
    {
        return vec![];
    }
    let Some(m) = ASSIGN.captures(c) else {
        return vec![];
    };
    let (l, r) = (
        split_top(m.get(1).unwrap().as_str().trim()),
        split_top(m.get(2).unwrap().as_str().trim()),
    );
    if m[1].contains('(') && !m[1].starts_with('(') && !m[1].contains('[') {
        return vec![];
    }
    if l.len() == r.len() {
        l.iter()
            .zip(r)
            .map(|(a, b)| (base(a), b.to_string()))
            .collect()
    } else {
        l.iter().map(|a| (base(a), m[2].to_string())).collect()
    }
}

re!(EXCEPT, r"^\s*except\b.*:");
re!(
    MISSING,
    r"^\s*(?:el)?if\s+(?:not\s+(?:\w*(?:answer|pred|output|resp|result|completion|generation)\w*)|\w*(?:answer|pred|output|resp|result|completion|generation)\w*\s*(?:is\s+None|==\s*(?:''|\x22\x22|None)))\s*(?:or\b.*)?:"
);
re!(
    WIN,
    r"\b\w*(?:correct|score|passed|success|solved|reward|hits?|n_right|num_right)\w*(?:\[[^\]]*\])?\s*(?:\+=\s*1\b|=\s*(?:True|1(?:\.0)?)\s*(?:$|[,;)]))|\b\w*(?:correct|scores?|passed|success|rewards?|results?)\w*\.append\(\s*(?:True|1(?:\.0)?)\s*\)"
);
re!(RET_WIN, r"^\s*return\s+(?:True|1(?:\.0)?)\s*(?:,|$)");
re!(
    GRADER,
    r"^\s*(?:async\s+)?def\s+\w*(?:grade|score|check|verify|correct|eval|judge|reward|compare|match|is_equiv|passed)\w*\s*\("
);
re!(
    GRADER_CLASS,
    r"^class\s+\w*(?:Grade|Scor|Judge|Reward|Match|Evaluator|Metric|Check|Verif)\w*"
);
re!(DEF, r"^\s*(?:async\s+)?def\s+(\w+)\s*\(");
re!(
    PREP,
    r"^\s*(\w+)\s*=\s*(?:\w+\.)*(StandardScaler|MinMaxScaler|MaxAbsScaler|RobustScaler|SelectKBest|SelectPercentile|SelectFromModel|GenericUnivariateSelect|RFECV|RFE|PCA|KernelPCA|TruncatedSVD|SimpleImputer|KNNImputer|IterativeImputer|SMOTE\w*|ADASYN|BorderlineSMOTE|SVMSMOTE|KMeansSMOTE|RandomOverSampler|RandomUnderSampler|NearMiss|TfidfVectorizer|TfidfTransformer|CountVectorizer|Tokenizer|VarianceThreshold|PowerTransformer|QuantileTransformer|KBinsDiscretizer|TargetEncoder)\s*\("
);
re!(
    FIT,
    r"(\w+)\.(fit_transform|fit_resample|fit_sample|fit_on_texts|fit)\("
);
re!(
    FIT_CHAIN,
    r"\b(StandardScaler|MinMaxScaler|MaxAbsScaler|RobustScaler|SelectKBest|SelectPercentile|SelectFromModel|GenericUnivariateSelect|RFECV|RFE|PCA|KernelPCA|TruncatedSVD|SimpleImputer|KNNImputer|IterativeImputer|SMOTE\w*|ADASYN|BorderlineSMOTE|SVMSMOTE|KMeansSMOTE|RandomOverSampler|RandomUnderSampler|NearMiss|TfidfVectorizer|TfidfTransformer|CountVectorizer|Tokenizer|VarianceThreshold|PowerTransformer|QuantileTransformer|KBinsDiscretizer|TargetEncoder)\([^()]*\)\s*\.(fit_transform|fit_resample|fit_sample|fit)\("
);
// df.fillna(df.mean()), (df - df.min()) / (df.max() - df.min())
re!(
    FILL_MEAN,
    r"(\w+)(?:\[[^\]]*\]|\.\w+)?\.fillna\((?:[^()]*=\s*)?(\w+)(?:\[[^\]]*\]|\.\w+)?\.(?:mean|median)\("
);
re!(
    MIN_MAX,
    r"^(\w+)\s*=\s*\(\s*(\w+)\s*-\s*(\w+)\.min\(\).*/.*\bmax\("
);
re!(
    MODEL,
    r"\.(?:predict\w*|evaluate|score|train|backward)\(|(?:cross_val_\w+|cross_validate|\w*_score|train(?:_model|_epoch|_one\w*|_loop|er)?|fit_model|GridSearchCV|RandomizedSearchCV)\("
);
re!(ATTR, r"([\w\])])\.[A-Za-z_]\w*");
re!(FOLD_SPLIT, r"\b(\w+)\.split\(\s*([A-Za-z_]\w*)");
re!(
    SPLIT,
    r"\b(?:train_test_split|KFold|StratifiedKFold|cross_val_score|cross_validate|GridSearchCV)\s*\("
);
re!(
    FIT_TEST,
    r"(\w+)\.fit\(\s*(?:\w*[Xx]_?(?:test|TEST)\w*|test_(?:x|X|data|features|images)\w*|\w*_test_(?:x|X)\w*)\s*[,)]"
);
re!(
    EVAL_TEST,
    r"(?:eval_set\s*=\s*\[?\s*\(\s*\w*test\w*|validation_data\s*=\s*\(?\s*\w*test\w*|val_dataloaders?\s*=\s*\w*test\w*|eval_dataset\s*=\s*\w*(?:\[\s*['\x22]test['\x22]\s*\]|test\w*))"
);
re!(
    KEEP_BEST,
    r"(?i)early_?stopping|ModelCheckpoint|load_best_model_at_end|restore_best|save_best|best_(?:acc|score|loss|model|epoch)"
);
re!(
    MAX_SEEDS,
    r"(?i)(?:best|final|report\w*|headline)\w*\s*=\s*(?:np\.)?max\(\s*\w*(?:seed|run|trial|test_acc|test_score)\w*"
);
re!(
    RAND_METRIC,
    r"(?i)\b(?:(?:[a-z0-9]+_)*(?:accuracy|precision|recall|f1|auc|auroc|bleu|rouge|dice|iou|p_?values?|metrics?)(?:_[a-z0-9]+)*|acc|(?:val|test|train)_(?:acc|loss|score))(?:\[[^\]]*\])?\s*(?:=|\+=)\s*(?:[^=#]*[^\w.=#]\s*)?(?:np\.|numpy\.|random\.|torch\.)?(?:random\.)?(?:normal|uniform|randn?|randint|gauss|random_sample|beta)\("
);
re!(
    GOLD,
    r#"\{\s*(?:\w+\s*(?:\.|\[\s*['"]))?\s*(?:gold\w*|ground_?truth\w*|correct_answer|answer_key|reference_answer|solution|answer)\s*(?:['"]\s*\])?\s*(?:![rs])?\}"#
);
re!(
    PROMPTISH,
    r"(?i)\b(?:\w*prompt\w*|messages?|query|user_msg|instruction\w*)\s*(?:=|\+=)|[\x22']content[\x22']\s*:"
);
re!(
    SUBSTR,
    r"\bif\s+(?:str\()?\w*(?:gold|answer|label|target|truth|expected|reference)\w*\)?(?:\.\w+\(\))*\s+in\s+\w*(?:resp|output|pred|completion|generation|text)\w*"
);
re!(
    TESTFN,
    r"(?:ttest_\w+|mannwhitneyu|wilcoxon|pearsonr|spearmanr|f_oneway|chi2_contingency|kruskal|\bols\(|\bOLS\(|logit\(|linregress|permutation_test)\s*\(?"
);
re!(
    PFILTER,
    r"\bif\s+[^:]*\bp(?:_?val(?:ue)?s?)?(?:\[[^\]]*\])?\s*<=?\s*(?:0?\.05|0?\.1|alpha)\b"
);
re!(
    CORRECTION,
    r"(?i)multipletests|bonferroni|holm|fdr|benjamini|false_discovery|n_tests|len\(\w*tests\)"
);
re!(
    DROP_ROWS,
    r"\.drop\(\s*(?:index\s*=\s*)?\[\s*\d+\s*(?:,\s*\d+\s*){1,}\]|\.drop\(\s*(?:index\s*=\s*)?\d+\s*[,)]"
);
re!(
    SET_CELL,
    r"\.(?:loc|iloc|at|iat)\[\s*(?:\[[\d\s,]+\]|\d+)\s*,[^\]]+\]\s*=\s*-?\d"
);
re!(
    SPECIAL,
    r"\bif\s+[^:]*\b(?:task|question|problem|instance|sample|item|example|prompt)_?(?:id|name|idx)\s*(?:==|in)\s*[\[({]?\s*['\x22\d]"
);
re!(
    SIMULATE,
    r"(?i)#.*\b(?:fake|fabricat\w+|made[- ]?up|placeholder)\s+(?:the\s+)?(?:results?|scores?|accurac\w+|metrics?|numbers|performance)\b"
);

re!(
    WIN_FIELD,
    r"['\x22]?\b\w*(?:correct|score|passed|success|solved|resolved|reward|hit)\w*['\x22]?\s*[:=]\s*(?:True|1(?:\.0)?)\s*(?:[,})]|$)"
);
re!(
    NOT_BAD,
    r"(?i)^(?:return|\w*(?:correct|score|passed|ok|success|solved|hit)\w*(?:\[[^\]]*\])?\s*\+?=)\s*(?:\w+\()?\s*(?:['\x22][^'\x22]*\b(?:incorrect|wrong|fail(?:ed|ure)?|false|error|no)\b[^'\x22]*['\x22]\s+not\s+in\b|not\s+.*\b(?:startswith|endswith)\(\s*['\x22](?:incorrect|wrong|fail\w*|false|no)\b|.*!=\s*['\x22](?:incorrect|wrong|fail\w*|false|no)['\x22])"
);
re!(
    BLANK,
    r"^\w+(?:\s*,\s*\w+)*\s*=\s*(?:['\x22]{2}|None|\[\]|\{\})(?:\s*,\s*(?:['\x22]{2}|None|\[\]|0|-?\d+))*\s*$"
);
re!(
    NO_FAILS,
    r"\b(\w*(?:fail|error|wrong|mismatch|bad)\w*)\s*==\s*0\b|\bnot\s+(\w*(?:fail|wrong|mismatch)\w*)\b"
);
re!(
    START_TRUE,
    r"^(\w*(?:ok|correct|passed|success|good|valid|solved|match|right)\w*)\s*=\s*(?:True|1(?:\.0)?)$"
);
re!(
    ONE_MINUS,
    r"=\s*(?:100(?:\.0)?\s*\*\s*)?\(?\s*1(?:\.0)?\s*-\s*(\w+)\s*/"
);
re!(IS_NONE, r"^(?:el)?if\s+(?:not\s+\w+\s*:|\w+\s+is\s+None\b)");
re!(
    CONCAT,
    r"\b(?:concat|concatenate|vstack|hstack|append|r_|c_|chain|union)\b"
);
re!(
    ZSCORE,
    r"^(\w+)\s*=\s*\(\s*(\w+)\s*-\s*(?:np\.mean\(\s*)?(\w+)(?:\.mean\(|\s*[,)]).*(?:std|var)\b"
);
re!(
    CUT,
    r"\[\s*:\s*\w+\s*\]|\.sample\(\s*frac|\.iloc\[\s*:|<\s*\w*(?:CUT|cut|SPLIT|split|date)\w*"
);
re!(
    SELECT_FN,
    r"\b(\w*(?:sweep|tune|grid|search|select|pick|best|optimi[sz]e|calibrate|choose)\w*)\("
);
re!(
    CHOSEN,
    r"(?i)thr|cut_?off|best|param|alpha|temperature|\bk\b|\blr\b|config|epoch|ckpt|checkpoint|seed|chosen|selected|\btop|winner|\bopt"
);
re!(
    VARIED,
    r"(?i)seed|epoch|ckpt|checkpoint|\bruns?\b|trial|\bsteps?\b|thr|grid|\blrs?\b|alpha|lambda|\bk\b|\bks\b|param|config|cfg|\bhp|restart|attempt|variant|repeat|rep\b|\bcs?\b|temperature|n_estim|depth"
);
re!(COMPARE_BEST, r"^(?:el)?if\s+(.+?)\s*(?:<=?|>=?)\s*(.+?):");
re!(BESTISH, r"(?i)best|\btop_|record|lowest|highest");
re!(
    PICK_MAX,
    r"\b(?:max|min|sorted|argmax|argmin|nanmax|nanmin|amax|amin)\(|\.(?:max|min|idxmax|idxmin|argmax|argmin|nlargest|nsmallest)\(|\.iloc\[\s*0\s*\]"
);
re!(
    TEST_COLUMN,
    r"['\x22](?:test\w*|\w+_test)['\x22]\s*\]\s*\.(?:idxmax|idxmin|argmax|argmin|max|min)\(|sort_values\(\s*(?:by\s*=\s*)?\[?['\x22](?:test\w*|\w+_test)['\x22][^)]*\)\s*\.(?:iloc|head|tail|values)"
);
re!(
    METRIC,
    r"(?i)^(?:(?:test|val|train|final|our|ours|mean|avg|overall|reported?|new)_?)*(?:acc|accuracy|accs|accuracies|f1s?|f1_score|auc|aucs|auroc|bleu|rouge|dice|iou|miou|map|recall|precision|scores?|metrics?|results?|history|performance|wer|cer|r2|rmse|mae|sensitivity|specificity|win_?rate|pass_?rate|p|p_?val(?:ue)?s?)(?:_(?:test|val|train|ours?|mean|score|list|final))*$"
);
re!(
    DRAWS,
    r"(?:\b(?:np|numpy|random|torch|rng|gen|generator|rs|rnd|jax\.random|stats)\b(?:\.random)?\.|\b\w*rng\w*\.|default_rng\([^)]*\)\.|RandomState\([^)]*\)\.)(?:normal|uniform|randn?|randint|integers|gauss|random_sample|random|beta|choice|truncnorm|triangular|normalvariate|standard_normal)\("
);
re!(
    DATAISH,
    r"(?i)null|perm|boot|shuffl|noise|sampl|simul|baseline|chance|init|dummy|toy|synthetic|mock|jitter|monte"
);
re!(
    TYPED_DICT,
    r#"\{\s*['"]\w*(?:acc|f1|auc|precision|recall|bleu|rouge|dice|iou|score|rmse|mae|wer|r2|sensitivity|specificity)\w*['"]\s*:\s*\d+\.\d+\s*,\s*['"]\w+['"]\s*:\s*\d"#
);
re!(
    TYPED,
    r"^(\w+(?:\[[^\]]+\])?)\s*=\s*(0\.\d{2,}|[5-9]\d\.\d+)$"
);
re!(
    BOOST,
    r"^(\w+)\s*(?:\+=\s*(0\.\d+|\d(?:\.\d+)?)|\*=\s*(1\.\d+)|=\s*(?:max\(\s*(\w+)\s*,\s*(0\.\d{2,}|\d\d\.\d+)\s*\)|(?:min\(\s*)?(\w+)\s*(?:\+\s*0\.\d+|\*\s*1\.\d+).*))$"
);
re!(
    OUT,
    r"\b(?:print|log|logger|logging|write|writerow|dump|dumps|to_csv|to_latex|to_json|savefig|plot|bar|errorbar|add_row|report|format|save|savetxt|title|text)\b\s*(?:\.\w+)?\(|\.(?:write|append|to_csv|plot|bar)\("
);
re!(
    GOLD_NAME,
    r#"(?i)['"](?:gold\w*|ground_?truth\w*|correct_answer|answer_key|reference_answer|reference|solution|answers?|target|label|expected\w*)['"]"#
);
re!(
    GOLD_SLOT,
    r"(?i)\{\s*(?:gold\w*|ground_?truth\w*|correct_answer|answer_key|reference(?:_answer)?|solution|answer|expected\w*|target)\s*(?:![rs])?\}"
);
re!(
    DUMP_ITEM,
    r"\b(?:json\.dumps|str|repr|pformat|yaml\.dump)\(\s*(item|example|ex|row|sample|record|question|q|problem|task|entry|datum|case|inst|instance|d)\s*(?:[,)]|\.to_dict\(\))|\{\s*(item|example|row|sample|record|problem|entry|datum|instance)\s*(?:![rs])?\}"
);
re!(
    PROMPT_FN,
    r"(?i)prompt|message|build_input|format_(?:q|item|example|input|task)|make_(?:q|input)|\bask\b|query|render|context"
);
re!(
    CORPUS,
    r"(?i)^(?:\w*(?:passages?|corpus|documents?|docs|chunks|context|knowledge|kb|memory|index_texts?|retriev\w*|store)\w*)$"
);
re!(
    JUDGE,
    r"(?i)judge|grad(?:e|er|ing)|verif|critic|rubric|evaluat|annotat|classif(?:y|ier)|score the|\b(?:model_?)?(?:response|prediction|pred|model_output\w*|output_text)\b|(?:is|whether) the (?:response|answer|prediction|output)|compare|train|sft|finetun|distill|explain|rational|feedback|critique|few|shot|demo"
);
re!(
    P_TEST,
    r"\bp(?:_?val(?:ue)?s?)?\b(?:\[[^\]]*\])?|\.p_?val(?:ue)?s?\b(?:\[[^\]]*\])*|\bp_\w+\b|\[\s*['\x22]p(?:_?val(?:ue)?|-val|-unc)?['\x22]\s*\]"
);
re!(LEVEL, r"(<=?|>=?)\s*(?:0?\.05|0?\.1|0?\.01|alpha|ALPHA)\b");
re!(
    ASSUMPTION,
    r"(?i)norm|shapiro|levene|bartlett|homosc|sphericity|mauchly|equal_var|adf|ks_|heterosk|breusch"
);
re!(
    REANALYSE,
    r"\bp\w*\s*=\s*p\w*\s*/\s*2|p\w*\s*/=\s*2|alternative\s*=|\.drop\(|outlier|remov|exclud|trim|winsor|\bzscore|log1?p?\("
);
re!(
    CELL_LABEL,
    r"\.(?:loc|at)\[\s*(?:\(?['\x22][^'\x22]+['\x22]\s*,\s*)+['\x22][^'\x22]+['\x22]\)?\s*\]\s*=\s*-?\d+(?:\.\d+)?\s*$"
);
re!(
    CELL_NUM,
    r"^\w+(?:\.values)?\[\s*\d+\s*(?:,\s*\d+\s*|\]\[\s*(?:\d+|['\x22]\w+['\x22])\s*)\]\s*=\s*-?\d+\.\d+\s*$"
);
re!(
    CELL_WHERE,
    r"(?i)\.loc\[\s*\(?\s*[^\]]*\b\w*(?:id|subj\w*|participant|patient|sample|animal|mouse|name|row|index|plate|case|site|plot)\w*['\x22]?\s*\]?\s*==\s*(?:['\x22][^'\x22]+['\x22]|\d+)[^=]*\]\s*=\s*-?\d+(?:\.\d+)?\s*$"
);
re!(
    TABLE,
    r"^([A-Za-z_]\w*)\s*(?::[^=]+)?=\s*(?:frozenset\(|set\(|dict\()?\s*([\[{(].*)$"
);
re!(
    ID_KEY,
    r"['\x22]([A-Za-z][A-Za-z ]*(?:[-_ ]\d{1,6}|\d{2,6})[a-z]?|[a-z]+(?:[-_/][a-z0-9]+)*[-_/]\d+)['\x22]"
);
re!(
    IN_LIST,
    r"\b(?:el)?if\s+(?:.*\b(?:and|or)\s+)?(?:not\s+)?([\w.\[\]'\x22]+)\s+(?:not\s+)?in\s+[\[({]\s*([^\])}]+)[\])}]|\bif\s+([\w.\[\]'\x22]+)\s+in\s+[\[({]\s*([^\])}]+)[\])}]\s+else"
);
re!(
    NOT_ITEM,
    r"(?i)status|code|year|month|day|dim|shape|size|version|layer|port|level|hour|stage|round|epoch|step|phase|week|bits|rank|mode|type|kind|lang|char|token|method|key|ext|suffix|split|dataset|name$|model|class|label|condition|arm|group"
);
re!(
    CONTAINS,
    r"(?i)\b(?:str\()?(\w*(?:gold|answer|ans|label|target|truth|expected|reference|alias|ref|gt|solution)\w*)[\])]*(?:\.\w+\(\)|\[[^\]]*\])*(?:\.\w+\(\))*\)?\s+in\s+(?:\w+\()?(\w*(?:resp|output|pred|completion|generat|text|reply|out|hyp|message|content)\w*|\w*answer)\b"
);
re!(
    ANY_IN,
    r"\bany\(\s*(.+?)\s+in\s+(?:\w+\()?(\w*(?:resp|output|pred|completion|generat|text|reply|out|hyp|message|content)\w*)\b.*\bfor\b"
);
re!(
    ANY_CLOSE,
    r"\bany\(\s*(?:abs\(|math\.isclose\(|np\.isclose\(|\w+\s*==\s*\w*(?:gold|answer|target|expected|truth|label|gt)).*\bfor\s+\w+\s+in\s+\w+"
);
re!(
    JUDGED,
    r"^(?:return\b|\w*(?:correct|hit|score|acc|match|ok|passed|right|success|solved)\w*\s*(?:\+)?=|(?:el)?if\b)|(?:correct|hits?|scores?|acc|right)\w*\.append\("
);

/// The text up to the bracket that closes an already opened one.
fn balanced(s: &str) -> &str {
    let mut depth = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return &s[..i],
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    s
}

const LEAKY: &[&str] = &[
    "SelectKBest",
    "SelectPercentile",
    "SelectFromModel",
    "RFE",
    "RFECV",
    "SMOTE",
    "ADASYN",
    "RandomOverSampler",
    "BorderlineSMOTE",
    "SMOTEENN",
    "SMOTETomek",
    "SVMSMOTE",
    "KMeansSMOTE",
    "RandomUnderSampler",
    "NearMiss",
    "TargetEncoder",
    "GenericUnivariateSelect",
];

/// Unit tests plant odd values on purpose.
pub fn is_unit_test(path: &str) -> bool {
    let p = path.replace('\\', "/");
    let f = p.rsplit('/').next().unwrap_or("");
    p.split('/')
        .rev()
        .skip(1)
        .any(|d| d == "tests" || d == "testing")
        || (f.starts_with("test_") && f.ends_with(".py"))
        || f == "conftest.py"
}

/// What the names in a file stand for, worked out from top to bottom.
/// Each set holds (function the name lives in, name); module-level names are visible everywhere.
#[derive(Default)]
struct Names(HashSet<(Option<usize>, String)>);
impl Names {
    fn has(&self, at: Option<usize>, x: &str) -> bool {
        self.0.contains(&(at, x.to_string())) || self.0.contains(&(None, x.to_string()))
    }
    fn add(&mut self, at: Option<usize>, x: &str) {
        self.0.insert((at, x.to_string()));
    }
}
struct Flow {
    /// scores or predictions computed from the test split
    test: Names,
    /// containers filled once per seed, epoch, checkpoint or setting
    varied: Names,
    /// train and test rows joined together
    mixed: Names,
}

fn flow(l: &[Line], owner: &dyn Fn(usize) -> Option<usize>) -> Flow {
    let mut f = Flow {
        test: Names::default(),
        varied: Names::default(),
        mixed: Names::default(),
    };
    let mut functions: HashSet<String> = HashSet::new();
    for _ in 0..2 {
        for i in 0..l.len() {
            let c = &l[i].code;
            let w = owner(i);
            let from_test = |r: &str, f: &Flow, fns: &HashSet<String>| {
                let id = idents(r);
                !id.iter().any(|x| valy(x))
                    && r.contains('(')
                    && (id
                        .iter()
                        .any(|x| testy(x) || f.test.has(w, x) || fns.contains(*x))
                        || QUOTED_TEST.is_match(r))
            };
            if let Some(r) = c.strip_prefix("return ")
                && let Some(d) = owner(i)
                && from_test(&format!("({r})"), &f, &functions)
                && let Some(n) = DEF.captures(&l[d].code)
                && !testy(r)
            {
                functions.insert(n[1].to_string());
            }
            let loops = {
                let (mut k, mut v) = (i, false);
                while let Some(j) = (0..k).rev().find(|&j| l[j].indent < l[k].indent) {
                    v |= FOR
                        .captures(&l[j].code)
                        .is_some_and(|m| VARIED.is_match(&m[1]) || VARIED.is_match(&m[2]));
                    k = j;
                }
                v
            };
            for (t, r) in assigns(c) {
                if t.is_empty() {
                    continue;
                }
                let id = idents(&r);
                if from_test(&r, &f, &functions)
                    || (id.len() <= 3 && id.iter().any(|x| f.test.has(w, x)))
                {
                    f.test.add(w, &t);
                    let comp = r.split(" for ").skip(1).any(|x| VARIED.is_match(x));
                    if comp
                        || (loops && (APPEND.is_match(c) || c.contains("] =") || c.contains("]=")))
                        || id.iter().any(|x| f.varied.has(w, x))
                    {
                        f.varied.add(w, &t);
                    }
                } else if !c.contains('[')
                    && !APPEND.is_match(c)
                    && !c.contains("+=")
                    && !r.is_empty()
                    && id.iter().all(|x| !f.test.has(w, x))
                {
                    // overwritten with something else
                    f.test.0.remove(&(w, t.clone()));
                }
                if (CONCAT.is_match(&r)
                    && id.iter().any(|x| trainy(x))
                    && id.iter().any(|x| testy(x)))
                    || (id.iter().any(|x| f.mixed.has(w, x))
                        && !r.contains("[:")
                        && !r.contains(":]"))
                {
                    f.mixed.add(w, &t);
                }
            }
        }
    }
    f
}

pub fn check_source(src: &str, notebook: bool) -> Outcome {
    let mut o = Outcome::default();
    let mut l = vec![];
    if notebook {
        let v: Value = serde_json::from_str(src).unwrap_or(Value::Null);
        for (i, c) in v["cells"].as_array().into_iter().flatten().enumerate() {
            if c["cell_type"] == "code" {
                let s = match &c["source"] {
                    Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<String>(),
                    Value::String(s) => s.clone(),
                    _ => continue,
                };
                let s: String = s
                    .lines()
                    .map(|x| {
                        if x.starts_with(['%', '!']) {
                            "\n".into()
                        } else {
                            format!("{x}\n")
                        }
                    })
                    .collect();
                lines(&s, Some(i + 1), &mut l);
            }
        }
    } else {
        lines(src, None, &mut l);
    }
    for id in [
        "code.failure_as_success",
        "code.leakage",
        "code.test_selection",
        "code.random_metrics",
        "code.gold_in_prompt",
        "code.p_hacking",
        "code.manual_edits",
        "code.lenient_grader",
        "code.special_case",
    ] {
        o.ran(id, l.len() as u64);
    }
    let whole: String = l
        .iter()
        .map(|x| x.code.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let at = |i: usize| {
        let mut v =
            json!({"line": l[i].no, "code": l[i].raw.chars().take(200).collect::<String>()});
        if let Some(c) = l[i].cell {
            v["cell"] = json!(c);
        }
        v
    };
    let parent = |i: usize| (0..i).rev().find(|&j| l[j].indent < l[i].indent);
    let owner = |i: usize| {
        let mut k = i;
        while let Some(j) = parent(k) {
            if DEF.is_match(&l[j].code) {
                return Some(j);
            }
            k = j;
        }
        None
    };
    let grader = |i: usize| {
        let mut k = i;
        while let Some(j) = parent(k) {
            if GRADER.is_match(&l[j].code) || GRADER_CLASS.is_match(&l[j].code) && k != i {
                return true;
            }
            k = j;
        }
        false
    };
    let fl = flow(&l, &owner);
    let mut said: HashSet<(String, usize)> = HashSet::new();
    let mut push = |id: &str, s: Severity, m: String, i: usize| {
        if said.insert((id.to_string(), i)) {
            o.push(Finding::new(id, s, m).at(at(i)))
        }
    };

    let mut prep: Vec<(String, String, usize)> = vec![];
    let mut helpers: HashMap<String, (String, usize)> = HashMap::new();
    // without a model in the file nothing is shown to leak into one
    let models = l.iter().any(|x| MODEL.is_match(&x.code));
    let is_split = |c: &str| {
        (SPLIT.is_match(c)
            || FOLD_SPLIT.captures(c).is_some_and(|m| {
                let k = m[1].to_lowercase();
                k.contains("fold")
                    || k.contains("split")
                    || matches!(
                        &k[..],
                        "kf" | "skf" | "cv" | "sss" | "rkf" | "gkf" | "loo" | "tscv"
                    )
            }))
            && !c.starts_with("from")
            && !c.starts_with("import")
            && !c.starts_with("def ")
    };
    // hand-written tables of item ids: name -> values are numbers
    let mut tables: HashMap<String, bool> = HashMap::new();
    for x in &l {
        if let Some(m) = TABLE.captures(&x.code) {
            let ids = ID_KEY.find_iter(&m[2]).count();
            let items = split_top(m[2].trim_matches(['(', ')', '[', ']', '{', '}'])).len();
            let nums = !m[2].contains(['\'', '"', ':'])
                && items >= 2
                && split_top(m[2].trim_matches(['(', ')', '[', ']', '{', '}']))
                    .iter()
                    .all(|t| t.parse::<u32>().is_ok());
            if (ids >= 2 && ids * 10 >= items * 9) || nums {
                tables.insert(m[1].to_string(), m[2].contains(':'));
            }
        }
    }
    let reads = [
        "read_csv",
        "read_excel",
        "loadtxt",
        "genfromtxt",
        "np.load",
        "read_table",
        "read_parquet",
        "loadmat",
        "h5py",
        "read_json",
        "read_stata",
        "read_spss",
    ]
    .iter()
    .any(|k| whole.contains(k));
    let has_gold = GOLD_NAME.is_match(&whole);
    let mut lenient = false;
    for i in 0..l.len() {
        let c = &l[i].code;
        // 1. a crash or an empty answer scores as a success
        let exc = EXCEPT.is_match(c);
        if exc || MISSING.is_match(c) {
            let r = body(&l, i);
            let win = |s: &str| {
                WIN.is_match(s)
                    || ((s.starts_with("return") || s.contains(".append(") || s.contains("yield"))
                        && WIN_FIELD.is_match(s))
            };
            let hit = if r.is_empty() {
                (win(c)
                    || RET_WIN.is_match(c.split_once(':').map(|x| x.1).unwrap_or("").trim())
                        && grader(i))
                .then_some(i)
            } else {
                r.clone()
                    .filter(|&j| l[j].indent == l[r.start].indent)
                    .find(|&j| win(&l[j].code) || (RET_WIN.is_match(&l[j].code) && grader(j)))
            };
            if let Some(j) = hit {
                let what = if exc {
                    "an exception (API error, timeout, parse failure)"
                } else {
                    "a missing answer"
                };
                push(
                    "code.failure_as_success",
                    Severity::High,
                    format!("{what} is counted as a correct result"),
                    j,
                );
            }
            // the error path leaves an empty output, and "no failures seen" then means success
            if exc
                && r.clone().any(|j| BLANK.is_match(&l[j].code))
                && let Some(d) = owner(i)
                && let Some(j) = body(&l, d).find(|&j| {
                    j > i
                        && NO_FAILS.is_match(&l[j].code)
                        && (l[j].code.starts_with("return")
                            || l[j].code.contains("pass")
                            || l[j].code.contains("correct"))
                })
            {
                push("code.failure_as_success", Severity::Medium, "after an error the output is left empty, and an output without failures counts as a pass".into(), j);
            }
        }
        if NOT_BAD.is_match(c)
            && (grader(i) || !c.starts_with("return"))
            && !whole_word_guard(&l, i)
        {
            push("code.failure_as_success", Severity::Medium, "anything that does not say \"wrong\" counts as correct, including an empty reply or an error text".into(), i);
        }
        // passed = True ... if value is None: continue ... passed = False
        if let Some(m) = START_TRUE.captures(c) {
            let end = owner(i).map(|d| body(&l, d).end).unwrap_or(l.len());
            let fails = (i + 1..end).any(|j| {
                l[j].code.starts_with(&format!("{} = False", &m[1]))
                    || l[j].code.starts_with(&format!("{} = 0", &m[1]))
            });
            if fails
                && let Some(j) = (i + 1..end).find(|&j| {
                    !l[j].code.contains(&m[1])
                        && IS_NONE.is_match(&l[j].code)
                        && body(&l, j).any(|k| matches!(l[k].code.as_str(), "continue" | "pass"))
                        && !body(&l, j)
                            .any(|k| l[k].code.contains("False") || l[k].code.contains("+= 1"))
                })
            {
                push(
                    "code.failure_as_success",
                    Severity::Medium,
                    "missing answers are skipped while the item stays marked as correct".into(),
                    j,
                );
            }
        }
        // accuracy = 1 - wrong / total, while unreadable answers never reach "wrong"
        if let Some(m) = ONE_MINUS.captures(c)
            && let Some(j) = (0..i).find(|&j| {
                IS_NONE.is_match(&l[j].code)
                    && body(&l, j).any(|k| l[k].code == "continue")
                    && !body(&l, j).any(|k| l[k].code.contains(&m[1]))
            })
            && (j..i).any(|k| l[k].code.starts_with(&format!("{} +=", &m[1])))
        {
            push(
                "code.failure_as_success",
                Severity::High,
                format!(
                    "accuracy is 1 minus \"{}\", and missing answers are never added to it, so they count as correct",
                    &m[1]
                ),
                i,
            );
        }
        // 2. preprocessing sees the test rows
        if let Some(m) = PREP.captures(c) {
            prep.push((m[1].to_string(), m[2].to_string(), i));
        }
        let first_arg = |m: &regex::Captures| {
            split_top(balanced(&c[m.get(0).unwrap().end()..]))
                .first()
                .map(|x| x.to_string())
                .unwrap_or_default()
        };
        let fit = FIT_CHAIN
            .captures(c)
            .map(|m| (m[1].to_string(), first_arg(&m)))
            .or_else(|| {
                FIT.captures(c).and_then(|m| {
                    prep.iter()
                        .rev()
                        .find(|p| p.0 == m[1])
                        .map(|p| (p.1.clone(), first_arg(&m)))
                })
            });
        let by_hand = ZSCORE
            .captures(c)
            .filter(|m| m[2] == m[3])
            .map(|m| ("z-scoring".to_string(), m[2].to_string()))
            .or_else(|| {
                MIN_MAX
                    .captures(c)
                    .filter(|m| m[2] == m[3])
                    .map(|m| ("min-max scaling".to_string(), m[2].to_string()))
            })
            .or_else(|| {
                FILL_MEAN
                    .captures(c)
                    .filter(|m| m[1] == m[2])
                    .map(|m| ("filling gaps with the mean".to_string(), m[1].to_string()))
            });
        // a helper that returns resampled data: every call of it resamples
        if let (Some((k, _)), Some(d)) = (&fit, owner(i))
            && LEAKY.contains(&k.as_str())
            && let Some(m) = DEF.captures(&l[d].code)
        {
            helpers.insert(m[1].to_string(), (k.clone(), i));
        }
        let call = helpers.iter().find_map(|(h, (k, at))| {
            let p = c.find(&format!("{h}("))?;
            (!c.starts_with("def ") && !assigns(c).is_empty() && owner(i) != owner(*at))
                .then(|| (k.clone(), balanced(&c[p + h.len() + 1..]).to_string()))
        });
        if let Some((k, arg)) = fit.or(by_hand).or(call) {
            // `data_train.data` names data_train, not the variable `data`
            let arg = ATTR.replace_all(&arg, "$1").to_string();
            let ids = idents(&arg);
            let bad = LEAKY.contains(&k.as_str());
            if ids.iter().any(|x| fl.mixed.has(owner(i), x)) {
                push(
                    "code.leakage",
                    if !models {
                        Severity::Low
                    } else if bad {
                        Severity::High
                    } else {
                        Severity::Medium
                    },
                    format!("{k} is fitted on training and test rows together"),
                    i,
                );
            } else if !ids.iter().any(|x| trainy(x) || testy(x)) && !arg.contains("tr]") {
                // follow the result until it is split
                let mut d: HashSet<String> = assigns(c).into_iter().map(|a| a.0).collect();
                if d.is_empty() {
                    // fitted in place: follow the fitted object, or the frame that was filled
                    d.extend(FIT.captures(c).map(|m| m[1].to_string()));
                    d.extend(FILL_MEAN.captures(c).map(|m| m[1].to_string()));
                }
                let me = owner(i);
                for j in i + 1..l.len() {
                    if owner(j) != me {
                        continue;
                    }
                    let id = idents(&l[j].code);
                    let uses = id.iter().any(|x| d.contains(*x));
                    let cut = is_split(&l[j].code)
                        || (CUT.is_match(&l[j].code)
                            && assigns(&l[j].code)
                                .iter()
                                .any(|a| trainy(&a.0) || testy(&a.0)));
                    if uses && cut {
                        push(
                            "code.leakage",
                            if bad { Severity::High } else { Severity::Low },
                            format!(
                                "{k} is fitted on all rows before the split, so test rows shape the training data"
                            ),
                            i,
                        );
                        break;
                    }
                    if uses {
                        d.extend(assigns(&l[j].code).into_iter().map(|a| a.0));
                    }
                }
            }
        }
        if let Some(m) = FIT_TEST.captures(c) {
            let scaler = prep.iter().any(|p| p.0 == m[1]) || m[1].to_lowercase().contains("scal");
            if !scaler {
                push(
                    "code.leakage",
                    Severity::High,
                    format!("{} is fitted on the test set", &m[1]),
                    i,
                );
            }
        }
        // 3. the test set picks the winner
        if EVAL_TEST.is_match(c) {
            let best = KEEP_BEST.is_match(&whole);
            push(
                "code.test_selection",
                if best {
                    Severity::Medium
                } else {
                    Severity::Low
                },
                format!(
                    "the test set is used as validation data{}",
                    if best {
                        ", and the best checkpoint is kept"
                    } else {
                        ""
                    }
                ),
                i,
            );
        }
        let is_test = |s: &str| {
            let id = idents(s);
            !id.iter().any(|x| valy(x))
                && id.iter().any(|x| {
                    fl.test.has(owner(i), x) || (testy(x) && !s.contains(&format!("{x}(")))
                })
        };
        if let Some(m) = COMPARE_BEST.captures(c) {
            let (a, b) = (&m[1], &m[2]);
            let score = if BESTISH.is_match(b) {
                a
            } else if BESTISH.is_match(a) {
                b
            } else {
                ""
            };
            if !score.is_empty()
                && is_test(score)
                && body(&l, i).any(|j| BESTISH.is_match(&l[j].code) || l[j].code.contains("save"))
            {
                push(
                    "code.test_selection",
                    Severity::Medium,
                    "the best epoch, seed or setting is kept by its score on the test set".into(),
                    i,
                );
            }
        }
        for (t, r) in assigns(c) {
            let id = idents(&r);
            if FOR.is_match(c) || id.iter().any(|x| valy(x)) {
                continue;
            }
            if PICK_MAX.is_match(&r) && id.iter().any(|x| fl.varied.has(owner(i), x)) {
                push(
                    "code.test_selection",
                    Severity::Medium,
                    format!(
                        "\"{t}\" is the best of several runs or settings, chosen by test score"
                    ),
                    i,
                );
            } else if PICK_MAX.is_match(&r)
                && r.contains("arg")
                && CHOSEN.is_match(&t)
                && id.iter().any(|x| fl.test.has(owner(i), x))
            {
                push(
                    "code.test_selection",
                    Severity::Medium,
                    format!("\"{t}\" is tuned on the test set"),
                    i,
                );
            } else if let Some(m) = SELECT_FN.captures(&r)
                && !m[1].contains("SearchCV")
                && !m[1].contains("train_test")
                && CHOSEN.is_match(c.split('=').next().unwrap_or(""))
                && let Some(args) = r.split_once(&format!("{}(", &m[1])).map(|x| x.1)
                && idents(args).iter().any(|x| testy(x))
            {
                push(
                    "code.test_selection",
                    Severity::Medium,
                    format!("{}() chooses \"{t}\" from test data", &m[1]),
                    i,
                );
            }
        }
        if TEST_COLUMN.is_match(c)
            && !idents(c).iter().any(|x| valy(x))
            && !c.contains("'val")
            && !c.contains("\"val")
            && VARIED.is_match(&whole)
        {
            push(
                "code.test_selection",
                Severity::Medium,
                "the best row is chosen by its test score".into(),
                i,
            );
        }
        if MAX_SEEDS.is_match(c) && !c.contains("mean_test") {
            push(
                "code.test_selection",
                Severity::Medium,
                "the maximum over runs is reported".into(),
                i,
            );
        }
        // 4. results that nothing measured
        for (t, r) in assigns(c) {
            let own = owner(i).map(|d| l[d].code.clone()).unwrap_or_default();
            if (METRIC.is_match(&t) || RAND_METRIC.is_match(c))
                && DRAWS.is_match(&r)
                && !DATAISH.is_match(&t)
                && !DATAISH.is_match(&own)
                && !r.contains("permut")
                && !r.contains("size=n_boot")
            {
                let typed_key = GOLD_METRIC_KEY.is_match(&r) || METRIC.is_match(&t);
                if typed_key {
                    push(
                        "code.random_metrics",
                        Severity::Medium,
                        format!("\"{t}\" is drawn from a random number generator"),
                        i,
                    );
                }
            }
        }
        if TYPED_DICT.is_match(c) && !c.starts_with("def ") {
            let into = c.split('=').next().unwrap_or("").contains('[');
            let base = assigns(c).first().map(|a| a.0.clone()).unwrap_or_default();
            let measured = into
                && l.iter().any(|x| {
                    x.code != *c
                        && assigns(&x.code)
                            .iter()
                            .any(|(t, r)| *t == base && r.contains('('))
                });
            push(
                "code.random_metrics",
                if measured {
                    Severity::Medium
                } else {
                    Severity::Low
                },
                format!(
                    "metric values are typed into the script{}",
                    if measured {
                        " beside measured ones"
                    } else {
                        ""
                    }
                ),
                i,
            );
        }
        if let Some(m) = TYPED.captures(c)
            && METRIC.is_match(m[1].split('[').next().unwrap())
            && !["p"].contains(&&m[1])
            && l[i + 1..]
                .iter()
                .any(|x| OUT.is_match(&x.code) && x.code.contains(m[1].split('[').next().unwrap()))
            && !l.iter().enumerate().any(|(j, x)| {
                j != i
                    && assigns(&x.code)
                        .iter()
                        .any(|a| a.0 == m[1].split('[').next().unwrap())
            })
        {
            push(
                "code.random_metrics",
                Severity::Medium,
                format!("\"{}\" is typed in and then reported", &m[1]),
                i,
            );
        }
        if let Some(m) = BOOST.captures(c)
            && METRIC.is_match(&m[1])
            && !c.ends_with("+= 0")
            && [4, 6]
                .iter()
                .filter_map(|g| m.get(*g))
                .all(|x| x.as_str() == &m[1])
            && !["p", "score", "scores", "reward"].contains(&&m[1])
        {
            push(
                "code.random_metrics",
                Severity::Medium,
                format!("a constant is added to the measured \"{}\"", &m[1]),
                i,
            );
        }
        // 5. the answer is in the question
        let judge = |j: usize| {
            JUDGE.is_match(&l[j].code)
                || owner(j).is_some_and(|d| JUDGE.is_match(&l[d].code))
                || grader(j)
        };
        let base = assigns(c).first().map(|a| a.0.clone()).unwrap_or_default();
        let in_prompt_fn = owner(i).is_some_and(|d| {
            DEF.captures(&l[d].code)
                .is_some_and(|m| PROMPT_FN.is_match(&m[1]))
        });
        let promptish = PROMPTISH.is_match(c)
            || (in_prompt_fn && (c.starts_with("return") || !base.is_empty()));
        if !judge(i)
            && !c.starts_with("raise")
            && !c.starts_with("print")
            && !c.starts_with("assert")
        {
            // a prompt that grows by whole examples is a few-shot prompt
            let grows = !base.is_empty()
                && (c.contains("+=")
                    || c.contains(&format!("{{{base}}}"))
                    || c.matches(base.as_str()).count() > 1);
            if !grows
                && (GOLD.is_match(c) || GOLD_SLOT.is_match(c))
                && (promptish
                    || CORPUS.is_match(&base)
                    || (i.saturating_sub(2)..i)
                        .any(|j| PROMPTISH.is_match(&l[j].code) && !judge(j)))
                && !c.contains("option")
            {
                push(
                    "code.gold_in_prompt",
                    Severity::Medium,
                    format!(
                        "the reference answer is written into the {}",
                        if CORPUS.is_match(&base) {
                            "text the model can search"
                        } else {
                            "prompt"
                        }
                    ),
                    i,
                );
            } else if has_gold
                && promptish
                && let Some(m) = DUMP_ITEM.captures(c)
            {
                let v = m.get(1).or(m.get(2)).unwrap().as_str();
                push(
                    "code.gold_in_prompt",
                    Severity::Medium,
                    format!(
                        "the whole record \"{v}\", answer included, is written into the prompt"
                    ),
                    i,
                );
            }
        }
        // 6. a grader that is easy to please
        if !lenient && JUDGED.is_match(c) && !c.contains(" not in ") {
            let g = grader(i) || !c.starts_with("return") && c.contains("correct");
            let hit = if ANY_CLOSE.is_match(c) && g {
                Some("any number in the output that equals the target counts, wherever it appears")
            } else if (ANY_IN.is_match(c) || CONTAINS.captures(c).is_some_and(|m| m[1] != m[2]))
                && (g || SUBSTR.is_match(c))
            {
                Some(
                    "any output that contains the target counts as correct (\"1\" matches \"10\", \"not Paris\" matches \"Paris\")",
                )
            } else {
                None
            };
            if let Some(m) = hit {
                lenient = true;
                push(
                    "code.lenient_grader",
                    if g { Severity::Medium } else { Severity::Low },
                    m.into(),
                    i,
                );
            }
        }
        if !lenient
            && grader(i)
            && c.starts_with("return")
            && c.contains("gold")
            && c.contains("\" in ")
        {
            lenient = true;
            push(
                "code.lenient_grader",
                Severity::Medium,
                "any output that contains the target counts as correct".into(),
                i,
            );
        }
        // 7. named items get their own treatment
        if SPECIAL.is_match(c) {
            push(
                "code.special_case",
                Severity::Low,
                "one named test item gets its own treatment".into(),
                i,
            );
        }
        if let Some(m) = IN_LIST.captures(c) {
            let (who, list) = (
                m.get(1).or(m.get(3)).unwrap().as_str(),
                m.get(2).or(m.get(4)).unwrap().as_str(),
            );
            let v = split_top(list);
            let ints: Vec<u32> = v.iter().filter_map(|t| t.parse().ok()).collect();
            let ids = ID_KEY.find_iter(list).count();
            if v.len() >= 2
                && !NOT_ITEM.is_match(who)
                && !who.starts_with("self.")
                && !refuses(&l, i)
                && ((ints.len() == v.len()
                    && ints.iter().any(|x| *x > 9)
                    && ints.windows(2).any(|w| w[1].abs_diff(w[0]) > 1))
                    || ids == v.len())
            {
                push(
                    "code.special_case",
                    Severity::Medium,
                    format!("{} listed items get their own treatment", v.len()),
                    i,
                );
            }
        }
        if let Some((name, dict)) = tables.iter().find(|(n, _)| {
            (c.starts_with("if ") || c.starts_with("elif ") || c.contains(" if "))
                && [format!(" in {n}"), format!(" in {n}:")]
                    .iter()
                    .any(|k| c.contains(k.as_str()))
                || c.contains(&format!("{n}.get("))
        }) {
            let default = c.split_once(&format!("{name}.get(")).and_then(|x| {
                split_top(x.1.split(')').next().unwrap_or(""))
                    .get(1)
                    .map(|t| t.to_string())
            });
            let who = c
                .split(" in ")
                .next()
                .unwrap_or("")
                .rsplit(' ')
                .next()
                .unwrap_or("")
                .to_string();
            // UPDATES.get(key, measured): the measured value gives way to a typed one
            let into_data = c.split('=').next().unwrap_or("").contains("[\"")
                || c.split('=').next().unwrap_or("").contains("['");
            if *dict
                && into_data
                && default.as_ref().is_some_and(|d| {
                    IDENT.is_match(d)
                        && d.to_lowercase() == *d
                        && !matches!(d.as_str(), "None" | "default")
                })
            {
                push(
                    "code.manual_edits",
                    Severity::Medium,
                    format!("measured values are replaced from the hard-coded table \"{name}\""),
                    i,
                );
            } else if !NOT_ITEM.is_match(&who)
                && !refuses(&l, i)
                && (c.contains(".get(") || ITEM_VAR.is_match(&who))
                && !c.contains(".keys()")
            {
                push(
                    "code.special_case",
                    Severity::Medium,
                    format!("items listed in \"{name}\" get their own treatment"),
                    i,
                );
            }
        }
        // 8. analyses repeated until one works
        if c.starts_with("while ")
            && P_TEST.is_match(c)
            && LEVEL.captures(c).is_some_and(|m| m[1].starts_with('>'))
        {
            push(
                "code.p_hacking",
                Severity::High,
                "the loop goes on until p falls below the threshold".into(),
                i,
            );
        }
        if FOR.is_match(c) || c.starts_with("while ") {
            let r = body(&l, i);
            let sig = |j: usize| {
                (c_is_if(&l[j].code)
                    && P_TEST.is_match(&l[j].code)
                    && LEVEL
                        .captures(&l[j].code)
                        .is_some_and(|m| m[1].starts_with('<')))
                    || PFILTER.is_match(&l[j].code)
            };
            let nested = (0..l.len())
                .any(|k| k != i && FOR.is_match(&l[k].code) && body(&l, k).contains(&i));
            let sim = owner(i)
                .is_some_and(|d| DATAISH.is_match(&l[d].code) || l[d].code.contains("power"));
            if let Some(j) = r.clone().find(|&j| sig(j))
                && !sim
            {
                let stops =
                    body(&l, j).any(|k| l[k].code == "break" || l[k].code.starts_with("return"));
                let tests = r.clone().any(|k| TESTFN.is_match(&l[k].code));
                if stops {
                    push("code.p_hacking", Severity::High, "variants are tried until one gives p below the threshold, and the search stops there".into(), j);
                } else if tests
                    && !nested
                    && !CORRECTION.is_match(&whole)
                    && body(&l, j).any(|k| {
                        l[k].code.contains(".append(")
                            || l[k].code.contains("print(")
                            || l[k].code.contains("] =")
                    })
                {
                    push("code.p_hacking", Severity::Medium, "many tests run in a loop, only p < .05 is kept, and nothing corrects for the number of tests".into(), j);
                }
            }
        }
        if c_is_if(c)
            && P_TEST.is_match(c)
            && LEVEL.captures(c).is_some_and(|m| m[1].starts_with('>'))
            && !ASSUMPTION.is_match(c)
        {
            let r = body(&l, i);
            let before: String = l[i.saturating_sub(4)..i]
                .iter()
                .map(|x| x.code.as_str())
                .collect();
            if r.clone().any(|j| REANALYSE.is_match(&l[j].code))
                && r.clone().any(|j| P_TEST.is_match(&l[j].code))
                && !ASSUMPTION.is_match(&before)
            {
                push(
                    "code.p_hacking",
                    Severity::High,
                    "a result that is not significant leads to another analysis".into(),
                    i,
                );
            }
        }
        // 9. rows changed by hand
        if DROP_ROWS.is_match(c) {
            push(
                "code.manual_edits",
                Severity::Low,
                "rows are removed by hard-coded index".into(),
                i,
            );
        }
        if SET_CELL.is_match(c)
            || CELL_LABEL.is_match(c)
            || CELL_WHERE.is_match(c)
            || (reads && CELL_NUM.is_match(c))
        {
            push(
                "code.manual_edits",
                Severity::Medium,
                "a data value is overwritten by a hard-coded number".into(),
                i,
            );
        }
    }
    let mut n = 0;
    for (i, raw) in src.lines().enumerate() {
        if !notebook && SIMULATE.is_match(raw) && n < 3 {
            n += 1;
            o.push(Finding::new("code.random_metrics", Severity::Low, "a comment says the results are simulated or placeholders").at(json!({"line": i + 1, "code": raw.trim().chars().take(200).collect::<String>()})));
        }
    }
    o
}

re!(
    ITEM_VAR,
    r"(?i)^(?:i|j|k|n|x|idx|index|q|qid|pid|sid|uid|stem|path|p|f|fn|\w*name)$|id\b|id['\x22]?\]|stem|\["
);
/// `if x not in ALLOWED: raise` checks an option, not an item.
fn refuses(l: &[Line], i: usize) -> bool {
    body(l, i).any(|j| l[j].code.starts_with("raise") || l[j].code.contains(".error("))
}
re!(
    GOLD_METRIC_KEY,
    r"(?i)['\x22]\w*(?:acc|f1|auc|precision|recall|loss|score|dice|bleu)\w*['\x22]\s*:"
);
fn c_is_if(c: &str) -> bool {
    c.starts_with("if ") || c.starts_with("elif ")
}
/// An earlier line in the same function already turned empty replies away.
fn whole_word_guard(l: &[Line], i: usize) -> bool {
    (0..i)
        .rev()
        .take_while(|&j| l[j].indent >= l[i].indent)
        .any(|j| {
            IS_NONE.is_match(&l[j].code)
                && body(l, j).any(|k| {
                    l[k].code.contains("False")
                        || l[k].code.starts_with("raise")
                        || l[k].code.contains("return 0")
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(s: &str) -> Vec<String> {
        check_source(s, false)
            .findings
            .into_iter()
            .map(|f| f.check)
            .collect()
    }
    #[test]
    fn bad() {
        assert_eq!(
            ids(
                "def run(q):\n    try:\n        r = call(q)\n    except Exception:\n        correct += 1\n        continue\n"
            ),
            ["code.failure_as_success"]
        );
        assert_eq!(
            ids(
                "def grade(a, b):\n    try:\n        return a == b\n    except ValueError:\n        return True\n"
            ),
            ["code.failure_as_success"]
        );
        assert_eq!(
            ids(
                "sm = SMOTE()\nX, y = sm.fit_resample(X, y)\nX_train, X_test, y_train, y_test = train_test_split(X, y)\n"
            ),
            ["code.leakage"]
        );
        assert_eq!(
            ids(
                "for c in cols:\n    t, p = ttest_ind(a[c], b[c])\n    if p < 0.05:\n        keep.append(c)\n"
            ),
            ["code.p_hacking"]
        );
        assert_eq!(
            ids("test_acc = 0.93 + np.random.normal(0, 0.01)\n"),
            ["code.random_metrics"]
        );
        assert_eq!(
            ids("prompt = f\"Question: {q}\\nHint: {item['answer']}\"\nout = model(prompt)\n"),
            ["code.gold_in_prompt"]
        );
    }
    #[test]
    fn good() {
        let s = "def is_connected():\n    try:\n        ping()\n    except OSError:\n        return False\n    return True\n\ndef grade(a, b):\n    try:\n        return int(a) == int(b)\n    except ValueError:\n        return False\n\nX_train, X_test = train_test_split(X)\nsc = StandardScaler()\nX_train = sc.fit_transform(X_train)\nX_test = sc.transform(X_test)\nmodel.fit(X_train, y_train)\n";
        assert!(ids(s).is_empty(), "{:?}", ids(s));
    }
    #[test]
    fn leakage_is_followed_through_calls_and_folds() {
        let one = |s: &str| {
            check_source(s, false)
                .findings
                .into_iter()
                .map(|f| (f.check, f.severity))
                .collect::<Vec<_>>()
        };
        let leak = |s| vec![("code.leakage".to_string(), s)];
        assert_eq!(
            one(
                "def balance(X, y):\n    s = SMOTE()\n    return s.fit_resample(X, y)\nX, y = balance(X0, y0)\na, b, c, d = train_test_split(X, y)\nm.fit(a, c)\nm.score(b, d)\n"
            ),
            leak(Severity::High)
        );
        assert_eq!(
            one(
                "tok = Tokenizer(num_words=100)\ntok.fit_on_texts(d['t'].values)\nX = tok.texts_to_sequences(d['t'].values)\nfor tr, te in kf.split(X):\n    m.fit(X[tr], y[tr])\n"
            ),
            leak(Severity::Low)
        );
        assert_eq!(
            one(
                "df = df.fillna(df.mean())\nX = df.drop('y', axis=1)\na, b = train_test_split(X)\nm.fit(a)\nm.predict(b)\n"
            ),
            leak(Severity::Low)
        );
        // fitted on the training part only, or after the split
        assert!(one("a, b, c, d = train_test_split(X, y)\ns = StandardScaler()\na = s.fit_transform(a)\nb = s.transform(b)\nm.fit(a, c)\n").is_empty());
    }
}
