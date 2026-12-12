// Ported from JavaScriptCore b3/air/AirCFG.h, AirBlockWorklist.h and b3/B3Procedure.cpp (appendBlocksInOrder), BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::BlockId;
use crate::code::Code;

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct BitVector {
    words: Vec<u64>,
    size: usize,
}

impl std::fmt::Debug for BitVector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl BitVector {
    pub fn new(size: usize) -> BitVector {
        BitVector { words: vec![0; size.div_ceil(64)], size }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn ensure_size(&mut self, size: usize) {
        if size > self.size {
            self.resize(size);
        }
    }

    pub fn resize(&mut self, size: usize) {
        self.words.resize(size.div_ceil(64), 0);
        if size < self.size {
            let rem = size % 64;
            if rem != 0 {
                let last = self.words.len() - 1;
                self.words[last] &= (1u64 << rem) - 1;
            }
        }
        self.size = size;
    }

    pub fn quick_get(&self, index: usize) -> bool {
        debug_assert!(index < self.size);
        (self.words[index / 64] >> (index % 64)) & 1 != 0
    }

    pub fn quick_set(&mut self, index: usize) -> bool {
        debug_assert!(index < self.size);
        let word = &mut self.words[index / 64];
        let mask = 1u64 << (index % 64);
        let old = *word & mask != 0;
        *word |= mask;
        old
    }

    pub fn quick_set_value(&mut self, index: usize, value: bool) -> bool {
        if value {
            self.quick_set(index)
        } else {
            self.quick_clear(index)
        }
    }

    pub fn quick_clear(&mut self, index: usize) -> bool {
        debug_assert!(index < self.size);
        let word = &mut self.words[index / 64];
        let mask = 1u64 << (index % 64);
        let old = *word & mask != 0;
        *word &= !mask;
        old
    }

    pub fn get(&self, index: usize) -> bool {
        if index >= self.size {
            return false;
        }
        self.quick_get(index)
    }

    pub fn contains(&self, index: usize) -> bool {
        self.get(index)
    }

    pub fn set(&mut self, index: usize) -> bool {
        self.ensure_size(index + 1);
        self.quick_set(index)
    }

    pub fn set_value(&mut self, index: usize, value: bool) -> bool {
        if value {
            self.set(index)
        } else {
            self.clear(index)
        }
    }

    pub fn add(&mut self, index: usize) -> bool {
        !self.set(index)
    }

    pub fn remove(&mut self, index: usize) -> bool {
        self.clear(index)
    }

    pub fn clear(&mut self, index: usize) -> bool {
        if index >= self.size {
            return false;
        }
        self.quick_clear(index)
    }

    pub fn clear_all(&mut self) {
        for w in &mut self.words {
            *w = 0;
        }
    }

    pub fn set_all(&mut self) {
        for w in &mut self.words {
            *w = u64::MAX;
        }
        let rem = self.size % 64;
        if rem != 0 {
            let last = self.words.len() - 1;
            self.words[last] &= (1u64 << rem) - 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    pub fn bit_count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn merge(&mut self, other: &BitVector) -> bool {
        self.ensure_size(other.size);
        let mut changed = false;
        for (i, &w) in other.words.iter().enumerate() {
            let old = self.words[i];
            self.words[i] |= w;
            changed |= old != self.words[i];
        }
        changed
    }

    pub fn filter(&mut self, other: &BitVector) {
        for (i, w) in self.words.iter_mut().enumerate() {
            *w &= other.words.get(i).copied().unwrap_or(0);
        }
    }

    pub fn exclude(&mut self, other: &BitVector) {
        for (i, w) in self.words.iter_mut().enumerate() {
            *w &= !other.words.get(i).copied().unwrap_or(0);
        }
    }

    pub fn find_bit(&self, start: usize, value: bool) -> usize {
        let mut index = start;
        while index < self.size {
            let word = self.words[index / 64];
            let word = if value { word } else { !word };
            let shifted = word >> (index % 64);
            if shifted != 0 {
                let result = index + shifted.trailing_zeros() as usize;
                return result.min(self.size);
            }
            index = (index / 64 + 1) * 64;
        }
        self.size
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(i, &w)| {
            let mut word = w;
            std::iter::from_fn(move || {
                if word == 0 {
                    return None;
                }
                let bit = word.trailing_zeros() as usize;
                word &= word - 1;
                Some(i * 64 + bit)
            })
        })
    }

    pub fn words(&self) -> &[u64] {
        &self.words
    }
}

#[derive(Clone, Default, Debug)]
pub struct BlockSet {
    bits: BitVector,
}

impl BlockSet {
    pub fn new() -> BlockSet {
        BlockSet::default()
    }

    pub fn add(&mut self, block: BlockId) -> bool {
        self.bits.add(block.0 as usize)
    }

    pub fn remove(&mut self, block: BlockId) -> bool {
        self.bits.clear(block.0 as usize)
    }

    pub fn contains(&self, block: BlockId) -> bool {
        self.bits.get(block.0 as usize)
    }

    pub fn clear(&mut self) {
        self.bits.clear_all();
    }

    pub fn size(&self) -> usize {
        self.bits.bit_count()
    }

    pub fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = BlockId> + '_ {
        self.bits.iter().map(|i| BlockId(i as u32))
    }
}

#[derive(Clone, Debug)]
pub struct BlockMap<T> {
    data: Vec<T>,
}

impl<T: Clone + Default> BlockMap<T> {
    pub fn new(size: usize) -> BlockMap<T> {
        BlockMap { data: vec![T::default(); size] }
    }

    pub fn with_value(size: usize, value: T) -> BlockMap<T> {
        BlockMap { data: vec![value; size] }
    }

    pub fn resize(&mut self, size: usize) {
        self.data.resize(size, T::default());
    }

    pub fn clear(&mut self) {
        for v in &mut self.data {
            *v = T::default();
        }
    }
}

impl<T> BlockMap<T> {
    pub fn size(&self) -> usize {
        self.data.len()
    }

    pub fn get(&self, block: BlockId) -> Option<&T> {
        self.data.get(block.0 as usize)
    }

    pub fn iter(&self) -> impl Iterator<Item = (BlockId, &T)> {
        self.data.iter().enumerate().map(|(i, v)| (BlockId(i as u32), v))
    }
}

impl<T> std::ops::Index<BlockId> for BlockMap<T> {
    type Output = T;
    fn index(&self, block: BlockId) -> &T {
        &self.data[block.0 as usize]
    }
}

impl<T> std::ops::IndexMut<BlockId> for BlockMap<T> {
    fn index_mut(&mut self, block: BlockId) -> &mut T {
        &mut self.data[block.0 as usize]
    }
}

pub struct CFG<'a> {
    code: &'a Code,
}

impl<'a> CFG<'a> {
    pub fn new(code: &'a Code) -> CFG<'a> {
        CFG { code }
    }

    pub fn code(&self) -> &'a Code {
        self.code
    }

    pub fn root(&self) -> BlockId {
        self.code.at(0).expect("root block")
    }

    pub fn new_map<T: Clone + Default>(&self) -> BlockMap<T> {
        BlockMap::new(self.code.block_storage_size())
    }

    pub fn successors(&self, node: BlockId) -> impl Iterator<Item = BlockId> + 'a {
        self.code.block(node).successor_blocks()
    }

    pub fn num_successors(&self, node: BlockId) -> usize {
        self.code.block(node).num_successors()
    }

    pub fn successor(&self, node: BlockId, index: usize) -> BlockId {
        self.code.block(node).successor_block(index)
    }

    pub fn predecessors(&self, node: BlockId) -> &'a [BlockId] {
        &self.code.block(node).predecessors
    }

    pub fn index(&self, node: BlockId) -> u32 {
        self.code.block(node).index()
    }

    pub fn node(&self, index: u32) -> Option<BlockId> {
        self.code.at(index as usize)
    }

    pub fn num_nodes(&self) -> u32 {
        self.code.size() as u32
    }
}

impl Code {
    pub fn cfg(&self) -> CFG<'_> {
        CFG::new(self)
    }
}

#[derive(Clone, Default, Debug)]
pub struct BlockWorklist {
    seen: BlockSet,
    stack: Vec<BlockId>,
}

impl BlockWorklist {
    pub fn new() -> BlockWorklist {
        BlockWorklist::default()
    }

    pub fn push(&mut self, node: BlockId) -> bool {
        if !self.seen.add(node) {
            return false;
        }
        self.stack.push(node);
        true
    }

    pub fn push_all(&mut self, nodes: impl IntoIterator<Item = BlockId>) {
        for node in nodes {
            self.push(node);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn not_empty(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn pop(&mut self) -> Option<BlockId> {
        self.stack.pop()
    }

    pub fn saw(&self, node: BlockId) -> bool {
        self.seen.contains(node)
    }

    pub fn seen(&self) -> &BlockSet {
        &self.seen
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockWith<T> {
    pub node: BlockId,
    pub data: T,
}

impl<T> BlockWith<T> {
    pub fn new(node: BlockId, data: T) -> BlockWith<T> {
        BlockWith { node, data }
    }
}

#[derive(Clone, Debug)]
pub struct ExtendedBlockWorklist<T> {
    seen: BlockSet,
    stack: Vec<BlockWith<T>>,
}

impl<T> Default for ExtendedBlockWorklist<T> {
    fn default() -> Self {
        ExtendedBlockWorklist { seen: BlockSet::default(), stack: Vec::new() }
    }
}

impl<T> ExtendedBlockWorklist<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn force_push_entry(&mut self, entry: BlockWith<T>) {
        self.stack.push(entry);
    }

    pub fn force_push(&mut self, node: BlockId, data: T) {
        self.force_push_entry(BlockWith::new(node, data));
    }

    pub fn push(&mut self, node: BlockId, data: T) -> bool {
        if !self.seen.add(node) {
            return false;
        }
        self.force_push(node, data);
        true
    }

    pub fn not_empty(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn pop(&mut self) -> Option<BlockWith<T>> {
        self.stack.pop()
    }

    pub fn saw(&self, node: BlockId) -> bool {
        self.seen.contains(node)
    }

    pub fn seen(&self) -> &BlockSet {
        &self.seen
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphVisitOrder {
    Pre,
    Post,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockWithOrder {
    pub node: BlockId,
    pub order: GraphVisitOrder,
}

impl BlockWithOrder {
    pub fn new(node: BlockId, order: GraphVisitOrder) -> BlockWithOrder {
        BlockWithOrder { node, order }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PostOrderBlockWorklist {
    worklist: ExtendedBlockWorklist<GraphVisitOrder>,
}

impl PostOrderBlockWorklist {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_pre(&mut self, node: BlockId) -> bool {
        self.worklist.push(node, GraphVisitOrder::Pre)
    }

    pub fn push_post(&mut self, node: BlockId) {
        self.worklist.force_push(node, GraphVisitOrder::Post);
    }

    pub fn push(&mut self, node: BlockId, order: GraphVisitOrder) -> bool {
        match order {
            GraphVisitOrder::Pre => self.push_pre(node),
            GraphVisitOrder::Post => {
                self.push_post(node);
                true
            }
        }
    }

    pub fn push_entry(&mut self, entry: BlockWithOrder) -> bool {
        self.push(entry.node, entry.order)
    }

    pub fn pop(&mut self) -> Option<BlockWithOrder> {
        self.worklist.pop().map(|r| BlockWithOrder::new(r.node, r.data))
    }

    pub fn is_empty(&self) -> bool {
        self.worklist.is_empty()
    }

    pub fn not_empty(&self) -> bool {
        self.worklist.not_empty()
    }

    pub fn saw(&self, node: BlockId) -> bool {
        self.worklist.saw(node)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphOrder {
    PreOrder,
    PostOrder,
}

fn append_in_order(cfg: &CFG<'_>, roots: &[BlockId], order: GraphOrder, entered: &mut BitVector, mut output: impl FnMut(BlockId)) {
    let mut stack: Vec<(BlockId, bool)> = Vec::with_capacity(128);
    for &root in roots.iter().rev() {
        stack.push((root, false));
    }
    while let Some((block, is_second_visit)) = stack.pop() {
        if is_second_visit {
            output(block);
            continue;
        }
        let index = cfg.index(block) as usize;
        entered.ensure_size(index + 1);
        if entered.quick_get(index) {
            continue;
        }
        entered.quick_set(index);
        if order == GraphOrder::PreOrder {
            output(block);
        } else {
            stack.push((block, true));
        }
        for successor in cfg.successors(block) {
            let successor_index = cfg.index(successor) as usize;
            if !entered.get(successor_index) {
                stack.push((successor, false));
            }
        }
    }
}

pub fn append_nodes_in_order(cfg: &CFG<'_>, order: GraphOrder, output: &mut Vec<BlockId>) {
    let mut entered = BitVector::new(cfg.num_nodes() as usize);
    append_in_order(cfg, &[cfg.root()], order, &mut entered, |b| output.push(b));
}

pub fn append_nodes_in_order_from_roots(cfg: &CFG<'_>, roots: &[BlockId], order: GraphOrder, output: &mut Vec<BlockId>) {
    let mut entered = BitVector::new(cfg.num_nodes() as usize);
    append_in_order(cfg, roots, order, &mut entered, |b| output.push(b));
}

pub fn append_node_indices_in_order(cfg: &CFG<'_>, order: GraphOrder, is_in_order: &mut BitVector, output: &mut Vec<u32>) {
    is_in_order.ensure_size(cfg.num_nodes() as usize);
    let root = cfg.root();
    append_in_order(cfg, &[root], order, is_in_order, |b| output.push(cfg.index(b)));
}

pub fn blocks_in_pre_order(code: &Code) -> Vec<BlockId> {
    let mut result = Vec::with_capacity(code.size());
    append_nodes_in_order(&code.cfg(), GraphOrder::PreOrder, &mut result);
    result
}

pub fn blocks_in_post_order(code: &Code) -> Vec<BlockId> {
    let mut result = Vec::with_capacity(code.size());
    append_nodes_in_order(&code.cfg(), GraphOrder::PostOrder, &mut result);
    result
}
