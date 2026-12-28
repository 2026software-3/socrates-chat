use std::collections::{HashMap, HashSet};

use super::{
    DisplayNode, DisplayTree, MAX_NODES, NodeKind, Origin, Outline, OutlineNode, PositionStatus,
    Relation, Rule, Transcript, TreeError,
};

pub fn parse_and_build(input: &Transcript, raw: &str) -> Result<(Outline, DisplayTree), TreeError> {
    let outline: Outline = serde_json::from_str(raw).map_err(TreeError::Json)?;
    let tree = validate_and_build(input, &outline)?;
    Ok((outline, tree))
}

struct RootLayout<'a> {
    has_original: bool,
    current_id: String,
    original_id: String,
    expected_roots: HashSet<&'a str>,
}

/// 結構與逐字引文驗證。不會將「關聯」當成「支持」的語意正確性保證。
/// 第 15 輪未收束不是錯誤；IndependentJudgment 可以是葉節點。
pub fn validate_and_build(input: &Transcript, outline: &Outline) -> Result<DisplayTree, TreeError> {
    let by_id = validate_nodes(input, outline)?;
    let current_id = format!("{}-C0", input.topic_id);
    let original_id = format!("{}-H0", input.topic_id);
    let layout = validate_roots_views_transitions(input, outline, &current_id, &original_id)?;
    let children = build_children_adjacency(outline, &by_id)?;
    verify_acyclic_and_expand(outline, &by_id, &layout, &children)
}

fn validate_nodes<'a>(
    input: &Transcript,
    outline: &'a Outline,
) -> Result<HashMap<&'a str, usize>, TreeError> {
    input.validate()?;
    if outline.topic_id != input.topic_id {
        return Err(TreeError::Rejected(
            Rule::TopicIdMismatch,
            "topic_id 與輸入不一致".into(),
        ));
    }
    if outline.title.trim().is_empty() {
        return Err(TreeError::Rejected(Rule::EmptyTitle, "title 為空".into()));
    }
    if outline.nodes.is_empty() || outline.nodes.len() > MAX_NODES {
        return Err(TreeError::Rejected(
            Rule::NodeCount,
            format!("節點數需介於 1 與 {MAX_NODES} 之間"),
        ));
    }

    let mut by_id: HashMap<&'a str, usize> = HashMap::new();
    let prefix = format!("{}-", input.topic_id);
    for (i, node) in outline.nodes.iter().enumerate() {
        if !node.id.starts_with(&prefix)
            || node.id.trim().is_empty()
            || node.label.trim().is_empty()
            || by_id.insert(node.id.as_str(), i).is_some()
        {
            return Err(TreeError::Rejected(
                Rule::NodeIdOrLabel,
                format!("節點 ID 或 label 不合法：{}", node.id),
            ));
        }
        if node.source_round == 0 || node.source_round > input.rounds.len() {
            return Err(TreeError::Rejected(
                Rule::SourceRoundOutOfRange,
                format!("{} 引用了不存在的輪次", node.id),
            ));
        }
        let round = &input.rounds[node.source_round - 1];
        let original = match (node.origin, node.kind) {
            (Origin::User, NodeKind::OpposingProposition)
            | (
                Origin::AssistantQuestionScenario,
                NodeKind::Claim
                | NodeKind::Premise
                | NodeKind::Boundary
                | NodeKind::Rebuttal
                | NodeKind::Precision
                | NodeKind::IndependentJudgment,
            ) => {
                return Err(TreeError::Rejected(
                    Rule::OriginKindMismatch,
                    format!("{} 將 AI 情境與使用者主張混淆", node.id),
                ));
            }
            (Origin::User, _) => &round.user_answer,
            (Origin::AssistantQuestionScenario, NodeKind::OpposingProposition) => {
                &round.ai_question
            }
        };
        if node.evidence.is_empty() || !original.contains(&node.evidence) {
            return Err(TreeError::Rejected(
                Rule::QuoteNotInRound,
                format!("{} 原文引文不在對應輪次", node.id),
            ));
        }
    }
    Ok(by_id)
}

fn validate_roots_views_transitions<'a>(
    input: &Transcript,
    outline: &Outline,
    current_id: &'a str,
    original_id: &'a str,
) -> Result<RootLayout<'a>, TreeError> {
    let roots: Vec<usize> = outline
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| n.parent.is_none().then_some(i))
        .collect();
    if !matches!(roots.len(), 1 | 2) {
        return Err(TreeError::Rejected(
            Rule::RootCount,
            "主論點需有一個目前根，或原先／目前兩個根".into(),
        ));
    }
    let has_original = roots.len() == 2;
    let expected_roots: HashSet<&'a str> = if has_original {
        HashSet::from([original_id, current_id])
    } else {
        HashSet::from([current_id])
    };
    for &root_idx in &roots {
        let root = &outline.nodes[root_idx];
        if !expected_roots.contains(root.id.as_str())
            || root.kind != NodeKind::Claim
            || root.origin != Origin::User
            || root.relation.is_some()
        {
            return Err(TreeError::Rejected(
                Rule::RootShape,
                "根節點須為使用者 Claim、ID 為 topic_id-H0/C0、relation=null".into(),
            ));
        }
    }
    if roots
        .iter()
        .map(|&i| outline.nodes[i].id.as_str())
        .collect::<HashSet<_>>()
        != expected_roots
    {
        return Err(TreeError::Rejected(
            Rule::RootShape,
            "根節點 ID 與模式不符".into(),
        ));
    }
    let views_match = match outline.views.as_slice() {
        [current] if !has_original => {
            current.status == PositionStatus::Current && current.root_id == current_id
        }
        [original, current] if has_original => {
            original.status == PositionStatus::Original
                && original.root_id == original_id
                && current.status == PositionStatus::Current
                && current.root_id == current_id
        }
        _ => false,
    };
    if !views_match {
        return Err(TreeError::Rejected(
            Rule::ViewsMismatch,
            "views 與根節點不一致".into(),
        ));
    }
    match outline.transitions.as_slice() {
        [] if !has_original => {}
        [transition] if has_original => {
            if transition.from_root != original_id
                || transition.to_root != current_id
                || transition.label.trim().is_empty()
            {
                return Err(TreeError::Rejected(
                    Rule::TransitionMismatch,
                    "轉向箭頭端點或標籤錯誤".into(),
                ));
            }
            if transition.source_round == 0
                || transition.source_round > input.rounds.len()
                || transition.evidence.is_empty()
                || !input.rounds[transition.source_round - 1]
                    .user_answer
                    .contains(&transition.evidence)
            {
                return Err(TreeError::Rejected(
                    Rule::TransitionQuoteNotInRound,
                    "轉向引文不在學生該輪原文".into(),
                ));
            }
        }
        _ => {
            return Err(TreeError::Rejected(
                Rule::TransitionMismatch,
                "單根不可有箭頭；雙根需有一條箭頭".into(),
            ));
        }
    }
    Ok(RootLayout {
        has_original,
        current_id: current_id.to_owned(),
        original_id: original_id.to_owned(),
        expected_roots,
    })
}

fn build_children_adjacency(
    outline: &Outline,
    by_id: &HashMap<&str, usize>,
) -> Result<Vec<Vec<usize>>, TreeError> {
    let mut children: Vec<Vec<usize>> = vec![vec![]; outline.nodes.len()];
    for (i, node) in outline.nodes.iter().enumerate() {
        let Some(parent_id) = node.parent.as_deref() else {
            continue;
        };
        let parent_idx = by_id.get(parent_id).copied().ok_or_else(|| {
            TreeError::Rejected(
                Rule::ParentMissing,
                format!("{} 指向不存在的 parent {}", node.id, parent_id),
            )
        })?;
        if i == parent_idx || node.relation.is_none() {
            return Err(TreeError::Rejected(
                Rule::ParentSelfOrNoRelation,
                format!("{} parent 自指或缺少 relation", node.id),
            ));
        }
        let expected = match node.kind {
            NodeKind::Claim | NodeKind::Premise => Relation::Support,
            NodeKind::Boundary => Relation::Qualify,
            NodeKind::Rebuttal => Relation::Attack,
            NodeKind::Precision => Relation::Precision,
            NodeKind::IndependentJudgment => Relation::Reflect,
            NodeKind::OpposingProposition => Relation::ContextOnly,
        };
        if node.relation != Some(expected) {
            return Err(TreeError::Rejected(
                Rule::RelationKindMismatch,
                format!(
                    "{} kind={:?} 應使用 relation={:?}，實際={:?}",
                    node.id, node.kind, expected, node.relation
                ),
            ));
        }
        let parent_node = &outline.nodes[parent_idx];
        if node.kind == NodeKind::IndependentJudgment
            && parent_node.kind == NodeKind::IndependentJudgment
            && node.source_round == parent_node.source_round
        {
            return Err(TreeError::Rejected(
                Rule::DuplicateIndependentJudgment,
                format!(
                    "{} 與其父節點為同輪重複的 IndependentJudgment，請合併或分支",
                    node.id
                ),
            ));
        }
        children[parent_idx].push(i);
    }
    Ok(children)
}

fn verify_acyclic_and_expand(
    outline: &Outline,
    by_id: &HashMap<&str, usize>,
    layout: &RootLayout<'_>,
    children: &[Vec<usize>],
) -> Result<DisplayTree, TreeError> {
    for node in &outline.nodes {
        check_ancestors_reach_root(node, &outline.nodes, by_id, &layout.expected_roots)?;
    }
    fn expand(idx: usize, nodes: &[OutlineNode], children: &[Vec<usize>]) -> DisplayNode {
        DisplayNode {
            node: nodes[idx].clone(),
            children: children[idx]
                .iter()
                .map(|&child| expand(child, nodes, children))
                .collect(),
        }
    }
    Ok(DisplayTree {
        topic_id: outline.topic_id.clone(),
        title: outline.title.clone(),
        node_count: outline.nodes.len(),
        review_status: "unreviewed".into(),
        root: expand(by_id[layout.current_id.as_str()], &outline.nodes, children),
        original_root: layout
            .has_original
            .then(|| expand(by_id[layout.original_id.as_str()], &outline.nodes, children)),
        views: outline.views.clone(),
        transitions: outline.transitions.clone(),
    })
}

fn check_ancestors_reach_root(
    node: &OutlineNode,
    nodes: &[OutlineNode],
    by_id: &HashMap<&str, usize>,
    root_ids: &HashSet<&str>,
) -> Result<(), TreeError> {
    let mut seen = HashSet::new();
    let mut cursor = node.id.as_str();
    loop {
        if !seen.insert(cursor) {
            return Err(TreeError::Rejected(
                Rule::Cycle,
                format!("{} 上方存在循環", node.id),
            ));
        }
        match nodes[by_id[cursor]].parent.as_deref() {
            Some(parent) => cursor = parent,
            None if root_ids.contains(cursor) => return Ok(()),
            None => {
                return Err(TreeError::Rejected(
                    Rule::NotConnectedToRoot,
                    format!("{} 沒有連到主根", node.id),
                ));
            }
        }
    }
}
