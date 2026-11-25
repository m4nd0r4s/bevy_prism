//! Construção do DAG por recurso, inferência de estágio, ordem topológica, lotes e DOT.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use bevy::ecs::resource::Resource;

use crate::diagnostic::{GraphDiagnostic, GraphSeverity};
use crate::{
    Access, GPU_AMBIGUITY, GPU_CYCLE, GPU_STAGE, GPU_UNKNOWN_LABEL, GpuResource, GpuStage, Scope,
};

/// Tipo de nó.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// Um dispatch de compute (agrupável com outros dispatches no mesmo compute pass).
    Dispatch,
    /// Um sistema de render do usuário (`add_prism_render_system`); sempre isolado.
    RenderSystem,
    /// Consumidor não executado ([`GpuConsumer`](crate::GpuConsumer)); só restringe o grafo.
    Consumer,
    /// Outro tipo de nó executado isoladamente (extensões futuras).
    Other(&'static str),
}

impl NodeKind {
    /// O Prism executa este nó.
    pub fn executes(self) -> bool {
        !matches!(self, NodeKind::Consumer)
    }

    /// Pode partilhar um compute pass com outros dispatches.
    pub fn batchable(self) -> bool {
        matches!(self, NodeKind::Dispatch)
    }
}

/// Um nó do grafo da GPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuNode {
    /// Nome exibido (diagnósticos, DOT, timings). Deve identificar o nó.
    pub name: String,
    /// Rótulos aceitos por [`GpuOrder`](crate::GpuOrder) (além de `name`).
    pub labels: Vec<String>,
    /// Tipo.
    pub kind: NodeKind,
    /// Escopo (inferência de estágio).
    pub scope: Scope,
    /// Estágio explícito; `None` = inferido.
    pub stage: Option<GpuStage>,
    /// Estágio mínimo para a inferência.
    pub min_stage: Option<GpuStage>,
    /// Ordem explícita (`JobOrder`): menor primeiro.
    pub order: i32,
    /// Ordem de spawn/registro (desempate final).
    pub seq: u64,
    /// Recursos acessados.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Rótulos que devem rodar antes.
    pub after: Vec<String>,
    /// Rótulos que devem rodar depois.
    pub before: Vec<String>,
}

impl GpuNode {
    /// Nó `name` do tipo `kind`, sem acessos, estágio inferido.
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            name: name.into(),
            labels: Vec::new(),
            kind,
            scope: Scope::Global,
            stage: None,
            min_stage: None,
            order: 0,
            seq: 0,
            accesses: Vec::new(),
            after: Vec::new(),
            before: Vec::new(),
        }
    }

    /// Estágio explícito.
    pub fn stage(mut self, s: GpuStage) -> Self {
        self.stage = Some(s);
        self
    }

    /// Escopo.
    pub fn scope(mut self, s: Scope) -> Self {
        self.scope = s;
        self
    }

    /// Estágio mínimo.
    pub fn min_stage(mut self, s: GpuStage) -> Self {
        self.min_stage = Some(s);
        self
    }

    /// Ordem explícita.
    pub fn order(mut self, o: i32) -> Self {
        self.order = o;
        self
    }

    /// Ordem de spawn.
    pub fn seq(mut self, s: u64) -> Self {
        self.seq = s;
        self
    }

    /// Rótulo extra.
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.labels.push(l.into());
        self
    }

    /// Acesso a um recurso.
    pub fn access(mut self, r: impl Into<GpuResource>, a: Access) -> Self {
        self.accesses.push((r.into(), a));
        self
    }

    /// Leitura.
    pub fn reads(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::Read)
    }

    /// Escrita.
    pub fn writes(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::Write)
    }

    /// Leitura e escrita.
    pub fn read_writes(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::ReadWrite)
    }

    /// Roda depois dos nós com o rótulo `l`.
    pub fn after(mut self, l: impl Into<String>) -> Self {
        self.after.push(l.into());
        self
    }

    /// Roda antes dos nós com o rótulo `l`.
    pub fn before(mut self, l: impl Into<String>) -> Self {
        self.before.push(l.into());
        self
    }

    fn matches(&self, label: &str) -> bool {
        self.name == label || self.labels.iter().any(|l| l == label)
    }
}

/// Por que uma aresta existe.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// Leitura depois de escrita (o destino lê o que a origem escreveu).
    ReadAfterWrite(GpuResource),
    /// Escrita depois de leitura (a origem lê o valor antigo antes de o destino sobrescrever).
    WriteAfterRead(GpuResource),
    /// Duas escritas, na ordem de submissão.
    WriteAfterWrite(GpuResource),
    /// Restrição explícita ([`GpuOrder`](crate::GpuOrder)) pelo rótulo dado.
    Order(String),
}

impl EdgeKind {
    fn describe(&self) -> String {
        match self {
            EdgeKind::ReadAfterWrite(r) => format!("RAW {}", r.short_name()),
            EdgeKind::WriteAfterRead(r) => format!("WAR {}", r.short_name()),
            EdgeKind::WriteAfterWrite(r) => format!("WAW {}", r.short_name()),
            EdgeKind::Order(l) => format!("GpuOrder \"{l}\""),
        }
    }
}

/// Uma aresta `from → to` (índices em [`PrismGraph::nodes`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphEdge {
    /// Origem (roda antes).
    pub from: usize,
    /// Destino (roda depois).
    pub to: usize,
    /// Motivo.
    pub kind: EdgeKind,
}

/// Plano calculado para um nó.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodePlan {
    /// Estágio (explícito ou inferido).
    pub stage: GpuStage,
    /// Posição na ordem global de execução (única).
    pub rank: u32,
    /// Lote (compute pass) dentro do estágio; nós com o mesmo `batch` partilham um pass.
    pub batch: u32,
    /// O estágio foi inferido.
    pub inferred: bool,
}

/// O que fazer com escritas ambíguas (duas escritas no mesmo recurso cuja ordem só é decidida
/// pela ordem de spawn).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AmbiguityPolicy {
    /// Não reporta.
    Ignore,
    /// Diagnóstico de aviso (padrão).
    #[default]
    Warn,
    /// Diagnóstico de erro (a ordem de spawn ainda é usada).
    Deny,
}

/// Configuração da construção do grafo (recurso do main world).
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct GraphSettings {
    /// Política para escritas ambíguas.
    pub ambiguity: AmbiguityPolicy,
    /// Agrupa dispatches consecutivos e independentes num único compute pass (padrão `true`).
    pub batching: bool,
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self {
            ambiguity: AmbiguityPolicy::Warn,
            batching: true,
        }
    }
}

/// O grafo da GPU de um frame: nós, arestas, plano (estágio, posição, lote) e diagnósticos.
///
/// No app, é um recurso do main world reconstruído todo frame pelo `prism_compute`
/// (para o inspector e para depuração: [`PrismGraph::to_dot`]).
#[derive(Resource, Clone, Debug, Default)]
pub struct PrismGraph {
    nodes: Vec<GpuNode>,
    edges: Vec<GraphEdge>,
    plans: Vec<NodePlan>,
    order: [Vec<usize>; 6],
    diagnostics: Vec<GraphDiagnostic>,
}

const NB: usize = 7;

/// DAG com 7 nós-barreira extras: `B_s → nó → B_{s+1}` para um nó no estágio `s`.
struct Dag {
    n: usize,
    adj: Vec<Vec<usize>>,
    radj: Vec<Vec<usize>>,
}

impl Dag {
    fn new(n: usize) -> Self {
        let mut d = Self {
            n,
            adj: vec![Vec::new(); n + NB],
            radj: vec![Vec::new(); n + NB],
        };
        for i in 0..NB - 1 {
            d.push(n + i, n + i + 1);
        }
        d
    }

    fn barrier(&self, s: usize) -> usize {
        self.n + s
    }

    fn push(&mut self, u: usize, v: usize) {
        if !self.adj[u].contains(&v) {
            self.adj[u].push(v);
            self.radj[v].push(u);
        }
    }

    fn has_edge(&self, u: usize, v: usize) -> bool {
        self.adj[u].contains(&v)
    }

    /// Caminho `from ⇝ to` (inclusive), se existir; `skip` ignora uma aresta.
    fn path(&self, from: usize, to: usize, skip: Option<(usize, usize)>) -> Option<Vec<usize>> {
        let mut parent: Vec<Option<usize>> = vec![None; self.adj.len()];
        let mut seen = vec![false; self.adj.len()];
        let mut q = VecDeque::new();
        seen[from] = true;
        q.push_back(from);
        while let Some(u) = q.pop_front() {
            if u == to {
                let mut p = vec![to];
                let mut c = to;
                while let Some(pr) = parent[c] {
                    p.push(pr);
                    c = pr;
                }
                p.reverse();
                return Some(p);
            }
            for &v in &self.adj[u] {
                if skip == Some((u, v)) || seen[v] {
                    continue;
                }
                seen[v] = true;
                parent[v] = Some(u);
                q.push_back(v);
            }
        }
        None
    }

    /// Acrescenta `u → v` se não fechar um ciclo; senão devolve o caminho `v ⇝ u`.
    fn try_add(&mut self, u: usize, v: usize) -> Result<bool, Vec<usize>> {
        if u == v {
            return Err(vec![u]);
        }
        if self.has_edge(u, v) {
            return Ok(false);
        }
        if let Some(p) = self.path(v, u, None) {
            return Err(p);
        }
        self.push(u, v);
        Ok(true)
    }

    fn reach(&self, from: usize, forward: bool) -> Vec<bool> {
        let g = if forward { &self.adj } else { &self.radj };
        let mut seen = vec![false; g.len()];
        let mut stack = vec![from];
        seen[from] = true;
        while let Some(u) = stack.pop() {
            for &v in &g[u] {
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        seen
    }

    /// Ordem topológica (Kahn) de todos os nós, incluindo barreiras.
    fn topo_all(&self) -> Vec<usize> {
        let total = self.adj.len();
        let mut indeg: Vec<usize> = self.radj.iter().map(Vec::len).collect();
        let mut heap: BinaryHeap<Reverse<usize>> =
            (0..total).filter(|&i| indeg[i] == 0).map(Reverse).collect();
        let mut out = Vec::with_capacity(total);
        while let Some(Reverse(u)) = heap.pop() {
            out.push(u);
            for &v in &self.adj[u] {
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    heap.push(Reverse(v));
                }
            }
        }
        out
    }
}

impl PrismGraph {
    /// Monta o grafo de um frame.
    ///
    /// 1. **Restrições duras:** estágios explícitos (`B_s → nó → B_{s+1}`, com barreiras entre
    ///    estágios) e [`GpuOrder`](crate::GpuOrder). Um ciclo aqui é erro [`GPU_CYCLE`] com o
    ///    caminho completo (a restrição que fecha o ciclo é ignorada).
    /// 2. **Arestas de dados**, por recurso, com a ordem de submissão `(JobOrder, spawn)`:
    ///    escritores em sequência (WAW); cada leitor depois do último escritor anterior (RAW) e
    ///    antes do próximo (WAR). Um leitor que vem antes de **todos** os escritores lê o
    ///    resultado deste frame (RAW de cada escritor), a não ser que isso feche um ciclo (ex.:
    ///    ping-pong), caso em que lê o valor anterior (WAR). Arestas de dados que contradizem
    ///    restrições duras são descartadas (leitura do frame anterior).
    /// 3. **Inferência de estágio** (nós sem estágio, dos consumidores para os produtores): o
    ///    estágio mais tarde possível antes do primeiro consumidor, respeitando o escopo
    ///    (`Global` → `FrameStart`/`FrameEnd`; `PerView` → os estágios por câmera) e o
    ///    `min_stage`; sem consumidor, o mais cedo possível (`FrameStart` para `Global`).
    /// 4. **Escritas ambíguas**: dois escritores com a mesma ordem explícita, pelo menos um só
    ///    escrevendo (`Access::Write`), sem outro caminho entre eles → [`GPU_AMBIGUITY`].
    /// 5. **Ordem**: topológica, com desempate por estágio, `JobOrder` e spawn.
    /// 6. **Lotes**: dispatches consecutivos sem aresta entre si partilham um compute pass.
    pub fn build(nodes: Vec<GpuNode>, settings: &GraphSettings) -> Self {
        let n = nodes.len();
        let mut dag = Dag::new(n);
        let mut edges: Vec<GraphEdge> = Vec::new();
        let mut diags: Vec<GraphDiagnostic> = Vec::new();
        let name = |nodes: &[GpuNode], i: usize| -> String {
            if i < n {
                nodes[i].name.clone()
            } else {
                barrier_name(i - n)
            }
        };

        // 1a. Estágios explícitos e mínimos.
        for (i, node) in nodes.iter().enumerate() {
            if let Some(s) = node.stage {
                let s = s.index();
                let _ = dag.try_add(dag.barrier(s), i);
                let _ = dag.try_add(i, dag.barrier(s + 1));
                if node.scope == Scope::PerView && !GpuStage::ALL[s].is_per_view() {
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Error,
                        GPU_STAGE,
                        format!(
                            "`{}` precisa da view (escopo por câmera), mas está no estágio global \
                             `{}`",
                            node.name,
                            GpuStage::ALL[s].name()
                        ),
                    );
                    d.help.push(
                        "use um estágio por câmera (BeforePrepass, AfterPrepass, AfterMainPass ou \
                         PostProcess)"
                            .into(),
                    );
                    diags.push(d);
                }
            } else if let Some(m) = node.min_stage {
                let _ = dag.try_add(dag.barrier(m.index()), i);
            }
        }

        // 1b. GpuOrder.
        let mut by_label: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            by_label.entry(node.name.as_str()).or_default().push(i);
            for l in &node.labels {
                let v = by_label.entry(l.as_str()).or_default();
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
        for (i, node) in nodes.iter().enumerate() {
            let cons = node
                .after
                .iter()
                .map(|l| (l, true))
                .chain(node.before.iter().map(|l| (l, false)));
            for (label, after) in cons {
                let Some(targets) = by_label.get(label.as_str()) else {
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Warning,
                        GPU_UNKNOWN_LABEL,
                        format!(
                            "`{}` pede para rodar {} de \"{label}\", mas nenhum nó tem esse rótulo \
                             neste frame",
                            node.name,
                            if after { "depois" } else { "antes" }
                        ),
                    );
                    if let Some(s) = closest(label, by_label.keys().copied()) {
                        d.help.push(format!("você quis dizer \"{s}\"?"));
                    }
                    diags.push(d);
                    continue;
                };
                for &m in targets {
                    if m == i {
                        continue;
                    }
                    let (u, v) = if after { (m, i) } else { (i, m) };
                    let kind = EdgeKind::Order(label.clone());
                    match dag.try_add(u, v) {
                        Ok(_) => edges.push(GraphEdge {
                            from: u,
                            to: v,
                            kind,
                        }),
                        Err(path) => {
                            // `path` = v ⇝ u; o ciclo é u → v ⇝ u.
                            let mut cycle = vec![u];
                            cycle.extend(path);
                            let mut d = GraphDiagnostic::new(
                                GraphSeverity::Error,
                                GPU_CYCLE,
                                format!(
                                    "ciclo nas dependências da GPU: `{}` → `{}` ({}) contradiz a \
                                     ordem já existente",
                                    nodes[u].name,
                                    nodes[v].name,
                                    kind.describe()
                                ),
                            );
                            d.path = cycle.iter().map(|&k| name(&nodes, k)).collect();
                            for w in cycle.windows(2) {
                                d.notes.push(format!(
                                    "`{}` → `{}`: {}",
                                    name(&nodes, w[0]),
                                    name(&nodes, w[1]),
                                    edge_reason(&edges, n, w[0], w[1], &kind)
                                ));
                            }
                            d.help.push(
                                "remova uma das restrições `GpuOrder` ou ajuste o `GpuStage`; a \
                                 restrição que fecha o ciclo foi ignorada"
                                    .into(),
                            );
                            diags.push(d);
                        }
                    }
                }
            }
        }

        // 2. Arestas de dados.
        let mut resources: Vec<GpuResource> = Vec::new();
        let mut accessors: HashMap<GpuResource, Vec<(usize, Access)>> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            for &(r, a) in &node.accesses {
                let list = accessors.entry(r).or_insert_with(|| {
                    resources.push(r);
                    Vec::new()
                });
                match list.iter_mut().find(|(k, _)| *k == i) {
                    Some((_, acc)) => *acc = acc.union(a),
                    None => list.push((i, a)),
                }
            }
        }
        let key = |i: usize| (nodes[i].order, nodes[i].seq, i);
        let mut waw: Vec<(usize, usize, GpuResource)> = Vec::new();
        let mut backward: Vec<(GpuResource, usize)> = Vec::new();
        let add = |dag: &mut Dag, edges: &mut Vec<GraphEdge>, u, v, kind| match dag.try_add(u, v) {
            Ok(true) => {
                edges.push(GraphEdge {
                    from: u,
                    to: v,
                    kind,
                });
                true
            }
            Ok(false) => {
                if !edges
                    .iter()
                    .any(|e| e.from == u && e.to == v && e.kind == kind)
                {
                    edges.push(GraphEdge {
                        from: u,
                        to: v,
                        kind,
                    });
                }
                true
            }
            Err(_) => false,
        };
        for &r in &resources {
            let list = &accessors[&r];
            let mut writers: Vec<usize> = list
                .iter()
                .filter(|(_, a)| a.writes())
                .map(|(i, _)| *i)
                .collect();
            writers.sort_by_key(|&i| key(i));
            for w in writers.windows(2) {
                // Só a aresta criada aqui pode ser um empate (uma restrição dura já existente
                // ordena os dois explicitamente).
                let fresh = !dag.has_edge(w[0], w[1]);
                if add(
                    &mut dag,
                    &mut edges,
                    w[0],
                    w[1],
                    EdgeKind::WriteAfterWrite(r),
                ) && fresh
                {
                    waw.push((w[0], w[1], r));
                }
            }
            for &(rd, a) in list {
                if a.writes() {
                    continue;
                }
                let prev = writers.iter().rev().find(|&&w| key(w) < key(rd));
                let next = writers.iter().find(|&&w| key(w) > key(rd));
                match prev {
                    Some(&p) => {
                        if add(&mut dag, &mut edges, p, rd, EdgeKind::ReadAfterWrite(r)) {
                            if let Some(&nx) = next {
                                add(&mut dag, &mut edges, rd, nx, EdgeKind::WriteAfterRead(r));
                            }
                        } else {
                            // O escritor anterior (na ordem de spawn) não pode vir antes do
                            // leitor (estágio ou ordem explícita): trata como leitor antes de
                            // todos os escritores (ex.: um consumidor `BeforePrepass` e um
                            // escritor `FrameEnd` criado depois de outro sem estágio).
                            backward.push((r, rd));
                        }
                    }
                    None if !writers.is_empty() => backward.push((r, rd)),
                    None => {}
                }
            }
        }
        // Leitores antes de todos os escritores: lêem o resultado deste frame se possível.
        for (r, rd) in backward {
            let mut writers: Vec<usize> = accessors[&r]
                .iter()
                .filter(|(_, a)| a.writes())
                .map(|(i, _)| *i)
                .collect();
            writers.sort_by_key(|&i| key(i));
            for w in writers {
                if !add(&mut dag, &mut edges, w, rd, EdgeKind::ReadAfterWrite(r)) {
                    add(&mut dag, &mut edges, rd, w, EdgeKind::WriteAfterRead(r));
                }
            }
        }

        // 3. Inferência de estágio, dos consumidores para os produtores.
        let mut stages: Vec<Option<(GpuStage, bool)>> = nodes
            .iter()
            .map(|nd| nd.stage.map(|s| (s, false)))
            .collect();
        let topo = dag.topo_all();
        for &i in topo.iter().rev() {
            if i >= n || stages[i].is_some() {
                continue;
            }
            let fwd = dag.reach(i, true);
            let bwd = dag.reach(i, false);
            let lb = (0..NB - 1)
                .rev()
                .find(|&s| bwd[dag.barrier(s)])
                .unwrap_or(0);
            let ub = (1..NB).find(|&s| fwd[dag.barrier(s)]).map(|s| s - 1);
            let candidates: &[usize] = match nodes[i].scope {
                Scope::Global => &[0, 5],
                Scope::PerView => &[1, 2, 3, 4],
            };
            let hi = ub.unwrap_or(5);
            let fits = candidates.iter().copied().filter(|&s| s >= lb && s <= hi);
            let pick = if ub.is_some() { fits.max() } else { fits.min() };
            let s = match pick {
                Some(s) => s,
                None => {
                    let s = if hi >= lb { hi } else { lb };
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Warning,
                        GPU_STAGE,
                        format!(
                            "não há estágio {} para `{}` entre {} e {}; usando {}",
                            match nodes[i].scope {
                                Scope::Global => "global (FrameStart/FrameEnd)",
                                Scope::PerView => "por câmera",
                            },
                            nodes[i].name,
                            GpuStage::ALL[lb].name(),
                            GpuStage::ALL[hi.min(5)].name(),
                            GpuStage::ALL[s.min(5)].name()
                        ),
                    );
                    d.help
                        .push("dê um `GpuStage` explícito ao nó ou aos seus vizinhos".into());
                    diags.push(d);
                    s.min(5)
                }
            };
            let _ = dag.try_add(dag.barrier(s), i);
            let _ = dag.try_add(i, dag.barrier(s + 1));
            stages[i] = Some((GpuStage::ALL[s], true));
        }

        // 4. Escritas ambíguas.
        if settings.ambiguity != AmbiguityPolicy::Ignore {
            let mut seen_pairs = HashSet::new();
            for &(u, v, r) in &waw {
                if nodes[u].order != nodes[v].order || !seen_pairs.insert((u, v)) {
                    continue;
                }
                let acc = |i: usize| {
                    accessors[&r]
                        .iter()
                        .find(|(k, _)| *k == i)
                        .map_or(Access::Read, |(_, a)| *a)
                };
                if acc(u).reads() && acc(v).reads() {
                    continue;
                }
                if dag.path(u, v, Some((u, v))).is_some() {
                    continue;
                }
                let sev = if settings.ambiguity == AmbiguityPolicy::Deny {
                    GraphSeverity::Error
                } else {
                    GraphSeverity::Warning
                };
                let mut d = GraphDiagnostic::new(
                    sev,
                    GPU_AMBIGUITY,
                    format!(
                        "escritas ambíguas em `{}`: `{}` e `{}` escrevem o recurso e só a ordem de \
                         spawn decide quem vem primeiro",
                        r.short_name(),
                        nodes[u].name,
                        nodes[v].name
                    ),
                );
                d.path = vec![nodes[u].name.clone(), nodes[v].name.clone()];
                d.help.push(format!(
                    "torne a ordem explícita: `GpuOrder::after(\"{}\")` em `{}`, `JobOrder` ou \
                     `GpuStage`",
                    nodes[u].name, nodes[v].name
                ));
                diags.push(d);
            }
        }

        // 5. Ordem topológica entre os nós reais.
        let stage_of = |i: usize| stages[i].map_or(GpuStage::FrameStart, |(s, _)| s);
        let mut indeg = vec![0usize; n];
        for u in 0..n {
            for &v in &dag.adj[u] {
                if v < n {
                    indeg[v] += 1;
                }
            }
        }
        let prio = |i: usize| Reverse((stage_of(i), nodes[i].order, nodes[i].seq, i));
        let mut heap: BinaryHeap<_> = (0..n).filter(|&i| indeg[i] == 0).map(prio).collect();
        let mut emitted = Vec::with_capacity(n);
        while let Some(Reverse((_, _, _, u))) = heap.pop() {
            emitted.push(u);
            for &v in &dag.adj[u] {
                if v < n {
                    indeg[v] -= 1;
                    if indeg[v] == 0 {
                        heap.push(prio(v));
                    }
                }
            }
        }
        debug_assert_eq!(emitted.len(), n, "o DAG deveria ser acíclico");
        let mut rank = vec![0u32; n];
        for (r, &i) in emitted.iter().enumerate() {
            rank[i] = r as u32;
        }

        // 6. Ordem por estágio e lotes.
        let mut order: [Vec<usize>; 6] = Default::default();
        for &i in &emitted {
            if nodes[i].kind.executes() {
                order[stage_of(i).index()].push(i);
            }
        }
        let mut batch = vec![0u32; n];
        let mut next_batch = 0u32;
        for list in &order {
            let mut current: Vec<usize> = Vec::new();
            for &i in list {
                let joins = settings.batching
                    && !current.is_empty()
                    && nodes[i].kind.batchable()
                    && nodes[current[0]].kind.batchable()
                    && !current.iter().any(|&c| dag.has_edge(c, i));
                if !joins {
                    next_batch += 1;
                    current.clear();
                }
                current.push(i);
                batch[i] = next_batch - 1;
            }
        }

        let plans = (0..n)
            .map(|i| NodePlan {
                stage: stage_of(i),
                rank: rank[i],
                batch: batch[i],
                inferred: stages[i].is_some_and(|(_, inf)| inf),
            })
            .collect();
        edges.sort_by_key(|e| (rank[e.from], rank[e.to]));
        Self {
            nodes,
            edges,
            plans,
            order,
            diagnostics: diags,
        }
    }

    /// Os nós, na ordem de entrada.
    pub fn nodes(&self) -> &[GpuNode] {
        &self.nodes
    }

    /// As arestas (ordenadas pela posição de execução).
    pub fn edges(&self) -> &[GraphEdge] {
        &self.edges
    }

    /// Plano do nó `i`.
    pub fn plan(&self, i: usize) -> NodePlan {
        self.plans[i]
    }

    /// Planos de todos os nós (mesma ordem de [`Self::nodes`]).
    pub fn plans(&self) -> &[NodePlan] {
        &self.plans
    }

    /// Nós executados no estágio, na ordem de execução.
    pub fn stage_order(&self, stage: GpuStage) -> &[usize] {
        &self.order[stage.index()]
    }

    /// Lotes (compute passes) do estágio, na ordem de execução.
    pub fn batches(&self, stage: GpuStage) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut last = None;
        for &i in self.stage_order(stage) {
            let b = self.plans[i].batch;
            if last != Some(b) {
                out.push(Vec::new());
                last = Some(b);
            }
            out.last_mut().expect("lote").push(i);
        }
        out
    }

    /// Diagnósticos (ciclos, ambiguidades, rótulos desconhecidos, estágios).
    pub fn diagnostics(&self) -> &[GraphDiagnostic] {
        &self.diagnostics
    }

    /// `true` se houver diagnóstico de erro.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(GraphDiagnostic::is_error)
    }

    /// Índice do primeiro nó com o nome ou rótulo `label`.
    pub fn find(&self, label: &str) -> Option<usize> {
        self.nodes.iter().position(|nd| nd.matches(label))
    }

    /// Existe caminho de `from` até `to` (só arestas entre nós; o estágio não conta).
    pub fn depends_on(&self, to: usize, from: usize) -> bool {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![from];
        while let Some(u) = stack.pop() {
            if u == to {
                return true;
            }
            for e in self.edges.iter().filter(|e| e.from == u) {
                if !seen[e.to] {
                    seen[e.to] = true;
                    stack.push(e.to);
                }
            }
        }
        false
    }

    /// Dump em Graphviz DOT: um cluster por estágio (nós na ordem de execução, com a posição e o
    /// lote), arestas com o motivo (`RAW buf3`, `GpuOrder "x"`). Consumidores em tracejado.
    ///
    /// ```
    /// # use prism_graph::*;
    /// let g = PrismGraph::build(vec![GpuNode::new("a", NodeKind::Dispatch)], &GraphSettings::default());
    /// assert!(g.to_dot().starts_with("digraph prism"));
    /// ```
    pub fn to_dot(&self) -> String {
        let mut s = String::from("digraph prism {\n  rankdir=LR;\n  node [shape=box];\n");
        for st in GpuStage::ALL {
            let members: Vec<usize> = (0..self.nodes.len())
                .filter(|&i| self.plans[i].stage == st)
                .collect();
            if members.is_empty() {
                continue;
            }
            let _ = writeln!(
                s,
                "  subgraph cluster_{} {{\n    label=\"{}{}\";",
                st.index(),
                st.name(),
                if st.is_per_view() {
                    " (por câmera)"
                } else {
                    ""
                }
            );
            let mut members = members;
            members.sort_by_key(|&i| self.plans[i].rank);
            for i in members {
                let nd = &self.nodes[i];
                let p = self.plans[i];
                let style = match nd.kind {
                    NodeKind::Consumer => ", style=dashed",
                    NodeKind::RenderSystem => ", style=rounded",
                    _ => "",
                };
                let _ = writeln!(
                    s,
                    "    n{i} [label=\"{}\\n#{} lote {}{}\"{style}];",
                    escape(&nd.name),
                    p.rank,
                    p.batch,
                    if p.inferred { " (inferido)" } else { "" }
                );
            }
            s.push_str("  }\n");
        }
        for e in &self.edges {
            let _ = writeln!(
                s,
                "  n{} -> n{} [label=\"{}\"];",
                e.from,
                e.to,
                escape(&e.kind.describe())
            );
        }
        s.push_str("}\n");
        s
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn barrier_name(i: usize) -> String {
    match GpuStage::from_index(i) {
        Some(s) => format!("‹início de {}›", s.name()),
        None => "‹fim do frame›".into(),
    }
}

fn edge_reason(edges: &[GraphEdge], n: usize, u: usize, v: usize, closing: &EdgeKind) -> String {
    if u >= n && v >= n {
        return "ordem dos estágios".into();
    }
    if u >= n || v >= n {
        return "estágio do nó".into();
    }
    let reasons: Vec<String> = edges
        .iter()
        .filter(|e| e.from == u && e.to == v)
        .map(|e| e.kind.describe())
        .collect();
    if reasons.is_empty() {
        closing.describe()
    } else {
        reasons.join(", ")
    }
}

fn closest<'a>(target: &str, options: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    options
        .map(|o| (edit_distance(target, o), o))
        .filter(|(d, o)| *d <= (o.len().max(target.len()) / 3).max(1))
        .min()
        .map(|(_, o)| o)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}
