use super::graph::*;
use super::node::*;
use std::fmt::Write;

fn target(t: &Target) -> String {
    format!("b{}({})", t.block.0, t.args.iter().map(|e| format!("{e:?}")).collect::<Vec<_>>().join(", "))
}

fn state(g: &Graph, f: FsId) -> String {
    let s = &g.states[f.0 as usize];
    let nl = s.nlocals as usize;
    let l: Vec<String> = s.slots[..nl.min(s.slots.len())].iter().map(|e| format!("{e:?}")).collect();
    let st: Vec<String> = s.slots[nl.min(s.slots.len())..].iter().map(|e| format!("{e:?}")).collect();
    format!("fs{}@{} [{}] [{}]", f.0, s.pc, l.join(" "), st.join(" "))
}

pub fn print(g: &Graph, title: &str) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "=== {title}");
    for b in g.live_blocks() {
        let blk = g.block(b);
        let ps: Vec<String> = blk.params.iter().map(|p| format!("v{}", p.0)).collect();
        let _ = writeln!(
            o,
            "b{}({}){}{}{} preds={:?}",
            b.0,
            ps.join(", "),
            blk.pc.map(|p| format!(" pc={p}")).unwrap_or_default(),
            if blk.loop_head { " loop" } else { "" },
            if blk.cold { " cold" } else { "" },
            blk.preds.iter().map(|p| p.0).collect::<Vec<_>>()
        );
        for &n in &blk.insts {
            let node = g.node(n);
            let kids: Vec<String> = node.kids.iter().map(|e| format!("{e:?}")).collect();
            let mut line =
                format!("  v{} = {}({}) pc={} ty={}", n.0, node.kind.name(), kids.join(", "), node.pc, node.ty.name());
            if let Some(f) = node.fs {
                let _ = write!(line, " {}", state(g, f));
            }
            if let Some(f) = node.cfs {
                let _ = write!(line, " catch {}", state(g, f));
            }
            if !node.fail.is_empty() {
                let _ = write!(line, " fail={:?}", node.fail.iter().map(|n| n.0).collect::<Vec<_>>());
            }
            let _ = writeln!(o, "{line}");
        }
        let t = match &blk.term {
            Term::None => "<none>".to_string(),
            Term::Jump(t) => format!("jump {}", target(t)),
            Term::Branch { cond, t, f } => format!("branch {cond:?} ? {} : {}", target(t), target(f)),
            Term::Return(e) => format!("return {e:?}"),
            Term::Throw { v, cfs } => {
                format!("throw {v:?}{}", cfs.map(|f| format!(" catch {}", state(g, f))).unwrap_or_default())
            }
            Term::Exit(f) => format!("exit {}", state(g, *f)),
        };
        let fail = if blk.fail.is_empty() {
            String::new()
        } else {
            format!(" fail={:?}", blk.fail.iter().map(|n| n.0).collect::<Vec<_>>())
        };
        let _ = writeln!(o, "  {t}{fail}");
    }
    o
}
