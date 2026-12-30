use super::*;
use std::process::ChildStdin;

#[derive(Default)]
pub struct Panel {
    pub provider: usize,
    pub selector: Option<String>,
    pub creating: bool,
    pub github: bool,
    pub sorted: bool,
    pub results: HashMap<usize, Option<u64>>,
    pub input: Option<ChildStdin>,
    pub single: Option<usize>,
    generation: u64,
}
impl Panel {
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.input = None;
        self.single = None;
        self.creating = false;
    }
    pub fn reset(&mut self) {
        self.cancel();
        self.results.clear();
        self.selector = None;
        self.sorted = false;
    }
}

impl State {
    pub fn pick_provider(&mut self, index: usize) {
        self.nodes.reset();
        self.nodes.provider = index;
        self.nodes_search = TextEdit::new("");
        self.message.clear();
    }
    pub fn create_selector(&mut self, index: usize) -> Result<()> {
        let mut next = self.profile.clone();
        let p = &mut next.providers[index];
        let name = self.label.text.trim().to_owned();
        ensure!(!p.selectors.contains_key(&name), "已有同名选择器。");
        let node = p.default.clone().context("请先设置默认节点")?;
        p.set_selector(&name, &node)?;
        self.persist(next)?;
        self.nodes.selector = Some(name);
        self.nodes.creating = false;
        Ok(())
    }
    pub fn remove_selector(&mut self, index: usize) -> Result<()> {
        let name = self
            .nodes
            .selector
            .as_ref()
            .context("请选择要移除的选择器")?;
        let mut next = self.profile.clone();
        let p = &mut next.providers[index];
        ensure!(
            !next
                .apps
                .iter()
                .any(|a| a.provider == p.name && a.selector.as_ref() == Some(name)),
            "仍有应用在使用这个选择器。"
        );
        p.selectors.remove(name);
        self.persist(next)?;
        self.nodes.selector = None;
        Ok(())
    }
    pub fn pick_node(&mut self, index: usize, slot: usize) -> Result<()> {
        let mut next = self.profile.clone();
        let p = &mut next.providers[index];
        let node = p.labels[slot].clone();
        if let Some(name) = &self.nodes.selector {
            p.set_selector(name, &node)?;
        } else {
            p.default = Some(node);
        }
        self.persist(next)
    }
    pub fn measure_nodes(&mut self, index: usize, single: Option<usize>) -> Result<()> {
        let handle = self.app.clone().context("界面正在初始化")?;
        let p = &self.profile.providers[index];
        self.nodes.cancel();
        self.nodes.provider = index;
        if let Some(slot) = single {
            self.nodes.results.remove(&slot);
        } else {
            self.nodes.results.clear();
        }
        self.nodes.single = single;
        let generation = self.nodes.generation;
        self.nodes.input = Some(engine::latency(
            &p.name,
            single,
            self.nodes.github,
            move |r| {
                handle.update(move |s, _| {
                    if generation != s.nodes.generation {
                        return;
                    }
                    match r {
                        Ok(Some(d)) if d.index > 0 => {
                            s.nodes.results.insert(d.index - 1, d.delay_ms);
                        }
                        Ok(_) => s.nodes.input = None,
                        Err(err) => {
                            s.nodes.input = None;
                            s.note(err.to_string());
                        }
                    }
                });
            },
        )?);
        Ok(())
    }
}
