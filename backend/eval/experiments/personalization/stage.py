"""Instrument a disposable copy. Fail closed if the production hooks change."""

import sys
from pathlib import Path

root = Path(sys.argv[1])
if not root.resolve().is_relative_to(Path("tmp/personalization").resolve()):
    raise ValueError("expected disposable build")


def patch(file, old, new):
    path = root / file
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError(old)
    path.write_text(text.replace(old, new))


# Production now uses B. Restore the old base before injecting the experiment
# switch so that A stays on v30 and B/C receive the instructions exactly once.
prompt = root / "selection_prompt.txt"
suffix = "\n" + (root / "focus.txt").read_text()
original = prompt.read_text()
if not original.endswith(suffix):
    raise ValueError("B selection policy changed")
prompt.write_text(original.removesuffix(suffix))
patch(
    "selection.rs",
    "system: PROMPT.replace(",
    """system: (if matches!(std::env::var("ARM").as_deref(), Ok("B"|"C")) {
    format!("{}\\n{}",PROMPT,include_str!("focus.txt"))
} else { PROMPT.to_owned() }).replace(""",
)
patch(
    "embedding.rs",
    "    let mut result = vec![mask(format!",
    """    if std::env::var("ARM").as_deref()==Ok("C") {
        return vec![mask(format!("{}\\n{}",source.reasons.as_deref().unwrap(),source.claim.as_deref().unwrap())),
          mask(dialogue),mask(turns.last().unwrap().content.clone())];
    }
    let mut result = vec![mask(format!""",
)
patch(
    "embedding.rs",
    "            q.iter()",
    """            if q.len()==3 {
                return q.iter().zip([0.5,0.3,0.2]).map(|(v,w)|w*v.iter().zip(d).map(|(a,b)|a*b).sum::<f32>()).sum::<f32>();
            }
            q.iter()""",
)
# A missing book vector must not force fallback when the connection is read-only.
p = root / "embedding.rs"
s = p.read_text()
start = s.index("        let mut tx = pool.begin()", s.index("for batch in missing.chunks"))
end = s.index("        tx.commit().await.map_err(|_| ())?;", start)
patch(
    p.name,
    s[start:end] + "        tx.commit().await.map_err(|_| ())?;",
    """
        for ((i, _, _), v) in batch.iter().zip(new) {
            result[*i] = v;
        }""",
)
