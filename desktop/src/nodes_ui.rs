use super::*;

pub fn view(s: &State) -> El {
    let Some((i, p)) = s
        .profile
        .providers
        .iter()
        .enumerate()
        .find(|(n, p)| *n == s.nodes.provider && !p.labels.is_empty())
        .or_else(|| {
            s.profile
                .providers
                .iter()
                .enumerate()
                .find(|(_, p)| !p.labels.is_empty())
        })
    else {
        return col()
            .gap(16.)
            .child(header(
                "节点",
                "添加订阅后，可以在这里创建选择器或测量延迟。",
                None,
            ))
            .child(button(
                "new-subscription",
                "添加代理商",
                true,
                !s.busy,
                |s, _| {
                    s.page(Page::Sources);
                    s.edit_source(None)
                },
            ));
    };
    let n = &s.nodes;
    let measuring = n.input.is_some();
    let mut providers = col().gap(4.).w_full();
    for (j, source) in s
        .profile
        .providers
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.labels.is_empty())
    {
        providers = providers.child(
            choice(
                format!("nodes-provider-{j}"),
                &source.name,
                i == j,
                !s.busy,
                move |s, _| s.pick_provider(j),
            )
            .w_full(),
        );
    }
    let mut left = card()
        .w(225.)
        .px(15.)
        .gap(9.)
        .child(heading("代理商"))
        .child(providers)
        .child(divider())
        .child(
            row()
                .w_full()
                .center_y()
                .child(heading("选择器"))
                .child(el().grow(1.))
                .child(button(
                    "new-selector",
                    if n.creating { "取消" } else { "新建" },
                    false,
                    !s.busy,
                    |s, _| {
                        s.nodes.creating = !s.nodes.creating;
                        s.label = TextEdit::new("");
                        s.message.clear();
                    },
                )),
        );
    if n.creating {
        left = left
            .child(field("selector-title", "名称", &s.label, false, |s| {
                &mut s.label
            }))
            .child(button(
                "create-selector",
                "创建选择器",
                true,
                !s.busy,
                move |s, _| {
                    let r = s.create_selector(i);
                    s.show_result(r);
                },
            ));
    }
    for (j, key) in std::iter::once(None)
        .chain(p.selectors.keys().map(Some))
        .enumerate()
    {
        let selected = key == n.selector.as_ref();
        let node = key.and_then(|k| p.selectors.get(k)).or(p.default.as_ref());
        let title = key.map(String::as_str).unwrap_or("默认节点");
        let id = key.cloned();
        left = left.child(
            col()
                .w_full()
                .gap(3.)
                .child(
                    choice(
                        format!("select-{j}"),
                        title,
                        selected,
                        !s.busy,
                        move |s, _| {
                            s.nodes.selector = id.clone();
                            s.message.clear();
                            s.nodes.creating = false;
                        },
                    )
                    .w_full(),
                )
                .child(small(node.map(String::as_str).unwrap_or("未选择")).truncate()),
        );
    }
    let users = s
        .profile
        .apps
        .iter()
        .filter(|a| a.provider == p.name && a.selector == n.selector && a.node.is_none())
        .map(|a| a.label())
        .collect::<Vec<_>>();
    let mut caption = if users.is_empty() {
        "可在应用设置里选择跟随此项".to_owned()
    } else {
        format!("{} 个应用跟随  ·  {}", users.len(), users.join("、"))
    };
    if n.selector.is_some() && users.is_empty() {
        left = left.child(button(
            "delete-selector",
            "移除选择器",
            false,
            !s.busy,
            move |s, _| {
                let r = s.remove_selector(i);
                s.show_result(r);
            },
        ));
    }
    if s.pending {
        caption = "有待应用的更改，重连后生效".into();
    }
    let chosen = n
        .selector
        .as_ref()
        .and_then(|k| p.selectors.get(k))
        .or(p.default.as_ref());
    let mut right = card()
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .px(16.)
        .gap(10.)
        .child(heading(n.selector.as_deref().unwrap_or("默认节点")).truncate())
        .child(small(caption).truncate())
        .child(divider())
        .child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(button(
                    "target",
                    if n.github { "GitHub" } else { "OpenAI" },
                    false,
                    !measuring,
                    |s, _| {
                        s.nodes.github = !s.nodes.github;
                        s.nodes.results.clear();
                    },
                ))
                .child(button(
                    "measure",
                    if measuring {
                        "停止测速".to_owned()
                    } else {
                        "全部测速".to_owned()
                    },
                    true,
                    !s.busy,
                    move |s, _| {
                        if measuring {
                            s.nodes.cancel();
                        } else {
                            let r = s.measure_nodes(i, None);
                            s.show_result(r);
                        }
                    },
                ))
                .child(el().grow(1.))
                .child(button(
                    "sort",
                    if n.sorted {
                        "原始顺序"
                    } else {
                        "按延迟排序"
                    },
                    false,
                    !n.results.is_empty() && !measuring,
                    |s, _| s.nodes.sorted = !s.nodes.sorted,
                )),
        )
        .child(field(
            "search-nodes",
            &format!(
                "搜索节点   ·   {} 个节点   ·   已测 {}",
                p.labels.len(),
                n.results.len()
            ),
            &s.nodes_search,
            false,
            |s| &mut s.nodes_search,
        ));
    let term = s.nodes_search.text.trim().to_lowercase();
    let mut slots = p
        .labels
        .iter()
        .enumerate()
        .filter(|(_, v)| v.to_lowercase().contains(&term))
        .collect::<Vec<_>>();
    if n.sorted {
        slots.sort_by_key(|(k, _)| n.results.get(k).copied().flatten().unwrap_or(u64::MAX));
    }
    let mut list = col()
        .w_full()
        .gap(5.)
        .key(format!("nodes-{i}-{term}-{}", n.sorted));
    if slots.is_empty() {
        list = list.child(small("没有匹配的节点"));
    }
    let len = slots.len();
    for (slot, name) in slots {
        let delay = match n.results.get(&slot) {
            Some(Some(v)) => format!("{v} ms"),
            Some(None) => "未连通".to_owned(),
            None if measuring && n.single.is_none_or(|v| v == slot) => "测量中".to_owned(),
            _ => "测速".to_owned(),
        };
        list = list.child(
            row()
                .w_full()
                .gap(6.)
                .center_y()
                .child(
                    choice(
                        format!("pick-{slot}"),
                        name,
                        chosen == Some(name),
                        !s.busy,
                        move |s, _| {
                            let r = s.pick_node(i, slot);
                            s.show_result(r);
                        },
                    )
                    .w(0.)
                    .min_w(0.)
                    .grow(1.),
                )
                .child(button(
                    format!("measure-{slot}"),
                    delay,
                    false,
                    !measuring && !s.busy,
                    move |s, _| {
                        let r = s.measure_nodes(i, Some(slot));
                        s.show_result(r);
                    },
                )),
        );
    }
    right = right.child(if len > 6 {
        list.h(246.).min_h(0.).scroll(ScrollSpec::default())
    } else {
        list
    });
    col()
        .w_full()
        .gap(14.)
        .child(header(
            "节点",
            "先选左侧的选择器，再点击节点。测速显示到目标站点的 HTTPS 延迟。",
            None,
        ))
        .child(row().w_full().gap(12.).child(left).child(right))
}
