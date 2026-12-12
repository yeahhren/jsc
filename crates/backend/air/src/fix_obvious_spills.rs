// Ported from JavaScriptCore b3/air/AirFixObviousSpills.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_early_def, is_early_use, is_late_def, Arg, ArgKind, Role};
use crate::basic_block::BlockId;
use crate::cfg::blocks_in_post_order;
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::{is_valid_form_static, Opcode};
use crate::reg::{Reg, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use crate::tmp::Tmp;
use crate::width::{Bank, Width};
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    AllBits,
    ZExt32,
    Match32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RegSlot {
    slot: u32,
    reg: Reg,
    mode: Mode,
}

impl RegSlot {
    fn less(&self, other: &RegSlot) -> bool {
        self.slot < other.slot || (self.slot == other.slot && self.reg < other.reg)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct SlotConst {
    slot: u32,
    constant: i64,
}

impl SlotConst {
    fn less(&self, other: &SlotConst) -> bool {
        self.slot < other.slot || (self.slot == other.slot && self.constant < other.constant)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct FrameAddress {
    opcode: Opcode,
    address: Arg,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct SlotAddr {
    slot: u32,
    address: FrameAddress,
}

impl SlotAddr {
    fn less(&self, other: &SlotAddr) -> bool {
        self.slot < other.slot
    }
}

#[derive(Clone, Copy, Debug)]
enum Alias {
    RegConst(Reg, i64),
    RegSlot(RegSlot),
    SlotConst(SlotConst),
    RegAddr(Reg, FrameAddress),
    SlotAddr(SlotAddr),
}

fn reg_bit(reg: Reg) -> u64 {
    1u64 << reg.index()
}

#[derive(Clone, Default, PartialEq)]
struct AliasLists {
    slot_const: Vec<SlotConst>,
    reg_slot: Vec<RegSlot>,
    slot_addr: Vec<SlotAddr>,
}

impl AliasLists {
    fn is_empty(&self) -> bool {
        self.slot_const.is_empty() && self.reg_slot.is_empty() && self.slot_addr.is_empty()
    }

    fn regs(&self) -> u64 {
        self.reg_slot.iter().fold(0, |acc, alias| acc | reg_bit(alias.reg))
    }

    fn clobber_slot(&mut self, slot: u32) -> bool {
        self.slot_const.retain(|alias| alias.slot != slot);
        self.slot_addr.retain(|alias| alias.slot != slot);
        let before = self.reg_slot.len();
        self.reg_slot.retain(|alias| alias.slot != slot);
        before != self.reg_slot.len()
    }

    fn clobber_reg(&mut self, reg: Reg) {
        self.reg_slot.retain(|alias| alias.reg != reg);
    }

    fn sort(&mut self) {
        self.slot_const.sort_by(|a, b| if a.less(b) { Ordering::Less } else if b.less(a) { Ordering::Greater } else { Ordering::Equal });
        self.reg_slot.sort_by(|a, b| if a.less(b) { Ordering::Less } else if b.less(a) { Ordering::Greater } else { Ordering::Equal });
        self.slot_addr.sort_by_key(|alias| alias.slot);
    }

    fn filter_vector_against<T: Copy>(own: &mut Vec<T>, other: &[T], less: impl Fn(&T, &T) -> bool, mut f: impl FnMut(&mut T, &T) -> bool) -> bool {
        let mut it = 0;
        let before = own.len();
        own.retain_mut(|alias| {
            while it < other.len() && less(&other[it], alias) {
                it += 1;
            }
            if it == other.len() {
                return false;
            }
            f(alias, &other[it])
        });
        before != own.len()
    }

    fn merge(&mut self, other: &AliasLists) -> bool {
        let mut changed = false;
        changed |= Self::filter_vector_against(&mut self.slot_const, &other.slot_const, |a, b| a.less(b), |a, b| *a == *b);
        changed |= Self::filter_vector_against(&mut self.slot_addr, &other.slot_addr, |a, b| a.less(b), |a, b| *a == *b);
        let mut mode_changed = false;
        changed |= Self::filter_vector_against(&mut self.reg_slot, &other.reg_slot, |a, b| a.less(b), |alias, other_alias| {
            if alias.reg != other_alias.reg || alias.slot != other_alias.slot {
                return false;
            }
            if alias.mode != Mode::Match32 && alias.mode != other_alias.mode {
                alias.mode = Mode::Match32;
                mode_changed = true;
            }
            true
        });
        changed | mode_changed
    }
}

const BITS_PER_LEVEL: u32 = 4;
const FAN_OUT: usize = 1 << BITS_PER_LEVEL;
const SLOTS_PER_LEAF: usize = FAN_OUT;
const MAX_SLOTS_IN_ONE_PAIR_OF_LISTS: usize = 256;

type Link = Option<Rc<Node>>;

#[derive(Clone)]
struct Leaf {
    regs: u64,
    lists: AliasLists,
    is_sorted: bool,
}

#[derive(Clone, Default)]
struct Branch {
    regs: u64,
    children: [Link; FAN_OUT],
}

#[derive(Clone)]
enum Node {
    Leaf(Leaf),
    Branch(Branch),
}

impl Node {
    fn regs(&self) -> u64 {
        match self {
            Node::Leaf(leaf) => leaf.regs,
            Node::Branch(branch) => branch.regs,
        }
    }

    fn regs_mut(&mut self) -> &mut u64 {
        match self {
            Node::Leaf(leaf) => &mut leaf.regs,
            Node::Branch(branch) => &mut branch.regs,
        }
    }

    fn as_leaf(&self) -> &Leaf {
        match self {
            Node::Leaf(leaf) => leaf,
            Node::Branch(_) => unreachable!("not a leaf"),
        }
    }

    fn as_leaf_mut(&mut self) -> &mut Leaf {
        match self {
            Node::Leaf(leaf) => leaf,
            Node::Branch(_) => unreachable!("not a leaf"),
        }
    }

    fn as_branch(&self) -> &Branch {
        match self {
            Node::Branch(branch) => branch,
            Node::Leaf(_) => unreachable!("not a branch"),
        }
    }

    fn as_branch_mut(&mut self) -> &mut Branch {
        match self {
            Node::Branch(branch) => branch,
            Node::Leaf(_) => unreachable!("not a branch"),
        }
    }
}

fn link_eq(a: &Link, b: &Link) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn child_index(slot: u32, level: u32) -> usize {
    ((slot >> (level * BITS_PER_LEVEL)) as usize) & (FAN_OUT - 1)
}

fn make_own(node: &mut Link, level: u32) -> &mut Node {
    if node.is_none() {
        *node = Some(Rc::new(if level != 0 {
            Node::Branch(Branch::default())
        } else {
            Node::Leaf(Leaf { regs: 0, lists: AliasLists::default(), is_sorted: true })
        }));
    }
    Rc::make_mut(node.as_mut().unwrap())
}

fn did_edit(node: &mut Link, level: u32) {
    let n = Rc::get_mut(node.as_mut().unwrap()).expect("edited node is shared");
    let is_empty;
    if level != 0 {
        let branch = n.as_branch_mut();
        let mut regs = 0;
        let mut empty = true;
        for child in branch.children.iter().flatten() {
            empty = false;
            regs |= child.regs();
        }
        branch.regs = regs;
        is_empty = empty;
    } else {
        let leaf = n.as_leaf_mut();
        is_empty = leaf.lists.is_empty();
        leaf.regs = leaf.lists.regs();
    }
    if is_empty {
        *node = None;
    }
}

fn own_leaf_of(link: &mut Link, level: u32, slot: u32, reg: Option<Reg>) -> &mut Leaf {
    let node = make_own(link, level);
    if let Some(reg) = reg {
        *node.regs_mut() |= reg_bit(reg);
    }
    match node {
        Node::Leaf(leaf) => leaf,
        Node::Branch(branch) => own_leaf_of(&mut branch.children[child_index(slot, level)], level - 1, slot, reg),
    }
}

fn clobber_slot_in(node: &mut Link, level: u32, slot: u32) {
    let n = make_own(node, level);
    if level != 0 {
        clobber_slot_in(&mut n.as_branch_mut().children[child_index(slot, level)], level - 1, slot);
    } else {
        n.as_leaf_mut().lists.clobber_slot(slot);
    }
    did_edit(node, level);
}

fn clobber_reg_in(node: &mut Link, level: u32, reg: Reg) {
    let n = make_own(node, level);
    if level != 0 {
        for child in n.as_branch_mut().children.iter_mut() {
            if child.as_ref().is_some_and(|c| c.regs() & reg_bit(reg) != 0) {
                clobber_reg_in(child, level - 1, reg);
            }
        }
    } else {
        n.as_leaf_mut().lists.clobber_reg(reg);
    }
    did_edit(node, level);
}

fn merge_nodes(own: &mut Link, other: &Link, level: u32) -> bool {
    if link_eq(own, other) || own.is_none() {
        return false;
    }
    let Some(other_node) = other else {
        *own = None;
        return true;
    };

    let mut changed = false;
    if level != 0 {
        let other_branch = other_node.as_branch();
        let mut is_same = true;
        for index in 0..FAN_OUT {
            if link_eq(&own.as_ref().unwrap().as_branch().children[index], &other_branch.children[index]) {
                continue;
            }
            let child = &mut make_own(own, level).as_branch_mut().children[index];
            changed |= merge_nodes(child, &other_branch.children[index], level - 1);
            is_same &= link_eq(child, &other_branch.children[index]);
        }
        if is_same {
            *own = other.clone();
            return changed;
        }
    } else {
        if own.as_ref().unwrap().as_leaf().lists == other_node.as_leaf().lists {
            *own = other.clone();
            return false;
        }
        changed = make_own(own, level).as_leaf_mut().lists.merge(&other_node.as_leaf().lists);
    }
    if changed {
        did_edit(own, level);
    }
    changed
}

struct SlotAliases {
    lists: AliasLists,
    root: Link,
    regs: u64,
    unsorted_slots: Vec<u32>,
    levels: u32,
    is_empty: bool,
    is_sorted: bool,
}

impl SlotAliases {
    fn levels_for(number_of_slots: usize) -> u32 {
        if number_of_slots <= MAX_SLOTS_IN_ONE_PAIR_OF_LISTS {
            return 0;
        }
        let mut levels = 1;
        while number_of_slots > SLOTS_PER_LEAF << (levels * BITS_PER_LEVEL) {
            levels += 1;
        }
        levels
    }

    fn new(levels: u32) -> Self {
        SlotAliases { lists: AliasLists::default(), root: None, regs: 0, unsorted_slots: Vec::new(), levels, is_empty: true, is_sorted: true }
    }

    fn assign(&mut self, other: &SlotAliases) {
        debug_assert!(self.levels == other.levels && other.is_sorted);
        self.regs = other.regs;
        self.is_empty = other.is_empty;
        self.is_sorted = true;
        if self.levels != 0 {
            self.root = other.root.clone();
            self.unsorted_slots.clear();
        } else {
            self.lists = other.lists.clone();
        }
    }

    fn take_from(&mut self, other: &mut SlotAliases) {
        if self.levels != 0 {
            self.root = None;
            self.assign(other);
            other.root = None;
        } else {
            self.assign(other);
        }
    }

    fn is_empty(&self) -> bool {
        self.is_empty
    }

    fn has_alias_of(&self, reg: Reg) -> bool {
        self.regs & reg_bit(reg) != 0
    }

    fn has_alias_of_any_reg(&self) -> bool {
        self.regs != 0
    }

    fn add_reg_slot(&mut self, alias: RegSlot) {
        self.own_lists_of(alias.slot, Some(alias.reg)).reg_slot.push(alias);
        self.regs |= reg_bit(alias.reg);
        self.is_empty = false;
    }

    fn add_slot_const(&mut self, alias: SlotConst) {
        self.own_lists_of(alias.slot, None).slot_const.push(alias);
        self.is_empty = false;
    }

    fn add_slot_addr(&mut self, alias: SlotAddr) {
        let lists = self.own_lists_of(alias.slot, None);
        lists.slot_addr.retain(|other| other.slot != alias.slot);
        lists.slot_addr.push(alias);
        self.is_empty = false;
    }

    fn contains_slot_addr(&self, alias: &SlotAddr) -> bool {
        self.lists_of(alias.slot).is_some_and(|lists| lists.slot_addr.contains(alias))
    }

    fn get_slot_addr(&self, slot: u32) -> Option<SlotAddr> {
        self.lists_of(slot).and_then(|lists| lists.slot_addr.iter().find(|alias| alias.slot == slot).copied())
    }

    fn contains_reg_slot(&self, alias: &RegSlot) -> bool {
        if !self.has_alias_of(alias.reg) {
            return false;
        }
        self.lists_of(alias.slot).is_some_and(|lists| lists.reg_slot.contains(alias))
    }

    fn contains_slot_const(&self, alias: &SlotConst) -> bool {
        self.lists_of(alias.slot).is_some_and(|lists| lists.slot_const.contains(alias))
    }

    fn get_reg_slot(&self, slot: u32) -> Option<RegSlot> {
        self.lists_of(slot).and_then(|lists| lists.reg_slot.iter().find(|alias| alias.slot == slot).copied())
    }

    fn get_slot_const(&self, slot: u32) -> Option<SlotConst> {
        self.lists_of(slot).and_then(|lists| lists.slot_const.iter().find(|alias| alias.slot == slot).copied())
    }

    fn clobber_reg(&mut self, reg: Reg) {
        if !self.has_alias_of(reg) {
            return;
        }
        if self.levels != 0 {
            clobber_reg_in(&mut self.root, self.levels, reg);
        } else {
            self.lists.clobber_reg(reg);
        }
        self.regs &= !reg_bit(reg);
        self.update_is_empty();
    }

    fn clobber_slot(&mut self, slot: u32) {
        if self.is_empty {
            return;
        }
        if self.levels == 0 {
            if self.lists.clobber_slot(slot) {
                self.regs = self.lists.regs();
            }
            self.update_is_empty();
            return;
        }
        let Some(lists) = self.lists_of(slot) else {
            return;
        };
        if !lists.reg_slot.iter().any(|alias| alias.slot == slot) && !lists.slot_const.iter().any(|alias| alias.slot == slot) && !lists.slot_addr.iter().any(|alias| alias.slot == slot) {
            return;
        }
        clobber_slot_in(&mut self.root, self.levels, slot);
        self.update_regs();
    }

    fn sort(&mut self) {
        if self.is_sorted {
            return;
        }
        self.is_sorted = true;
        if self.levels == 0 {
            self.lists.sort();
            return;
        }
        for slot in std::mem::take(&mut self.unsorted_slots) {
            match self.leaf_of(slot) {
                Some(leaf) if !leaf.is_sorted => {}
                _ => continue,
            }
            let leaf = own_leaf_of(&mut self.root, self.levels, slot, None);
            leaf.lists.sort();
            leaf.is_sorted = true;
        }
    }

    fn merge(&mut self, other: &SlotAliases) -> bool {
        debug_assert!(self.is_sorted && other.is_sorted);
        let changed = if self.levels != 0 { merge_nodes(&mut self.root, &other.root, self.levels) } else { self.lists.merge(&other.lists) };
        if !changed {
            return false;
        }
        self.update_regs();
        true
    }

    fn update_is_empty(&mut self) {
        self.is_empty = if self.levels != 0 { self.root.is_none() } else { self.lists.is_empty() };
    }

    fn update_regs(&mut self) {
        self.update_is_empty();
        if self.levels != 0 {
            self.regs = self.root.as_ref().map_or(0, |root| root.regs());
        } else {
            self.regs = self.lists.regs();
        }
    }

    fn leaf_of(&self, slot: u32) -> Option<&Leaf> {
        let mut node = self.root.as_deref();
        let mut level = self.levels;
        while let Some(n) = node {
            if level == 0 {
                break;
            }
            node = n.as_branch().children[child_index(slot, level)].as_deref();
            level -= 1;
        }
        node.map(|n| n.as_leaf())
    }

    fn lists_of(&self, slot: u32) -> Option<&AliasLists> {
        if self.levels == 0 {
            return Some(&self.lists);
        }
        self.leaf_of(slot).map(|leaf| &leaf.lists)
    }

    fn own_lists_of(&mut self, slot: u32, reg: Option<Reg>) -> &mut AliasLists {
        self.is_sorted = false;
        if self.levels == 0 {
            return &mut self.lists;
        }
        let leaf = own_leaf_of(&mut self.root, self.levels, slot, reg);
        if std::mem::replace(&mut leaf.is_sorted, false) {
            self.unsorted_slots.push(slot);
        }
        &mut leaf.lists
    }
}

struct State {
    const_regs: u64,
    constants: [i64; 64],
    addr_regs: u64,
    addresses: [Option<FrameAddress>; 64],
    slot_aliases: SlotAliases,
}

impl State {
    fn new(levels: u32) -> Self {
        State { const_regs: 0, constants: [0; 64], addr_regs: 0, addresses: [None; 64], slot_aliases: SlotAliases::new(levels) }
    }

    fn clone_state(&self) -> Self {
        let mut result = State::new(self.slot_aliases.levels);
        result.assign(self);
        result
    }

    fn assign(&mut self, other: &State) {
        self.const_regs = other.const_regs;
        self.copy_constants(other);
        self.slot_aliases.assign(&other.slot_aliases);
    }

    fn take_from(&mut self, other: &mut State) {
        self.const_regs = other.const_regs;
        self.copy_constants(other);
        self.slot_aliases.take_from(&mut other.slot_aliases);
    }

    fn copy_constants(&mut self, other: &State) {
        if other.const_regs != 0 {
            self.constants = other.constants;
        }
        self.addr_regs = other.addr_regs;
        if other.addr_regs != 0 {
            self.addresses = other.addresses;
        }
    }

    fn is_empty(&self) -> bool {
        self.const_regs == 0 && self.addr_regs == 0 && self.slot_aliases.is_empty()
    }

    fn has_no_slot_alias(&self) -> bool {
        self.slot_aliases.is_empty()
    }

    fn has_no_reg_alias(&self) -> bool {
        self.const_regs == 0 && self.addr_regs == 0 && !self.slot_aliases.has_alias_of_any_reg()
    }

    fn add_alias(&mut self, alias: Alias) {
        match alias {
            Alias::RegConst(reg, constant) => {
                self.const_regs |= reg_bit(reg);
                self.constants[reg.index() as usize] = constant;
            }
            Alias::RegSlot(alias) => self.slot_aliases.add_reg_slot(alias),
            Alias::SlotConst(alias) => self.slot_aliases.add_slot_const(alias),
            Alias::RegAddr(reg, address) => {
                self.addr_regs |= reg_bit(reg);
                self.addresses[reg.index() as usize] = Some(address);
            }
            Alias::SlotAddr(alias) => self.slot_aliases.add_slot_addr(alias),
        }
    }

    fn contains(&self, alias: &Alias) -> bool {
        match alias {
            Alias::RegConst(reg, constant) => self.constant_for_reg(*reg) == Some(*constant),
            Alias::RegSlot(alias) => self.slot_aliases.contains_reg_slot(alias),
            Alias::SlotConst(alias) => self.slot_aliases.contains_slot_const(alias),
            Alias::RegAddr(reg, address) => self.address_for_reg(*reg) == Some(*address),
            Alias::SlotAddr(alias) => self.slot_aliases.contains_slot_addr(alias),
        }
    }

    fn address_for_reg(&self, reg: Reg) -> Option<FrameAddress> {
        if self.addr_regs & reg_bit(reg) == 0 {
            return None;
        }
        self.addresses[reg.index() as usize]
    }

    fn address_for(&self, arg: &Arg) -> Option<FrameAddress> {
        if arg.is_reg() {
            return self.address_for_reg(arg.reg());
        }
        if arg.is_stack() {
            return self.slot_aliases.get_slot_addr(arg.stack_slot().0).map(|alias| alias.address);
        }
        None
    }

    fn constant_for_reg(&self, reg: Reg) -> Option<i64> {
        if self.const_regs & reg_bit(reg) == 0 {
            return None;
        }
        Some(self.constants[reg.index() as usize])
    }

    fn constant_for(&self, arg: &Arg) -> Option<i64> {
        if arg.is_reg() {
            return self.constant_for_reg(arg.reg());
        }
        if arg.is_stack() {
            return self.slot_aliases.get_slot_const(arg.stack_slot().0).map(|alias| alias.constant);
        }
        None
    }

    fn clobber_reg(&mut self, reg: Reg) {
        self.const_regs &= !reg_bit(reg);
        self.addr_regs &= !reg_bit(reg);
        self.slot_aliases.clobber_reg(reg);
    }

    fn clobber_slot(&mut self, slot: u32) {
        self.slot_aliases.clobber_slot(slot);
    }

    fn sort(&mut self) {
        self.slot_aliases.sort();
    }

    fn merge(&mut self, other: &State) -> bool {
        let mut changed = false;
        let mut surviving_const_regs = 0u64;
        let mut regs = self.const_regs;
        while regs != 0 {
            let index = regs.trailing_zeros();
            regs &= regs - 1;
            let reg = Reg::from_index(index);
            if other.constant_for_reg(reg) == Some(self.constants[index as usize]) {
                surviving_const_regs |= 1u64 << index;
            }
        }
        if surviving_const_regs != self.const_regs {
            self.const_regs = surviving_const_regs;
            changed = true;
        }
        let mut surviving_addr_regs = 0u64;
        let mut regs = self.addr_regs;
        while regs != 0 {
            let index = regs.trailing_zeros();
            regs &= regs - 1;
            if other.address_for_reg(Reg::from_index(index)) == self.addresses[index as usize] {
                surviving_addr_regs |= 1u64 << index;
            }
        }
        if surviving_addr_regs != self.addr_regs {
            self.addr_regs = surviving_addr_regs;
            changed = true;
        }
        changed |= self.slot_aliases.merge(&other.slot_aliases);
        changed
    }
}

fn is_spill_slot(code: &Code, arg: &Arg) -> bool {
    arg.is_stack() && code.stack_slot(arg.stack_slot()).is_spill()
}

fn may_rematerialize_frame_addresses(code: &Code) -> bool {
    let frame = &code.policy().frame;
    !(frame.emits_frame && frame.shrink_wraps)
}

fn is_rematerializable_address(code: &Code, arg: &Arg) -> bool {
    if !may_rematerialize_frame_addresses(code) {
        return false;
    }
    if arg.is_stack() {
        return !code.stack_slot(arg.stack_slot()).is_spill();
    }
    arg.is_addr() && (arg.base() == Tmp::from(FRAME_POINTER_REGISTER) || arg.base() == Tmp::from(STACK_POINTER_REGISTER))
}

fn for_all_aliases(code: &Code, state: &State, inst: &Inst) -> Vec<Alias> {
    let mut result = Vec::new();
    if inst.args.len() < 2 {
        return result;
    }
    let a0 = &inst.args[0];
    let a1 = &inst.args[1];
    match inst.kind.opcode {
        Opcode::Lea64 => {
            if inst.args.len() == 2 && a1.is_reg() && *a1 != Arg::from(Tmp::from(FRAME_POINTER_REGISTER)) && is_rematerializable_address(code, a0) {
                result.push(Alias::RegAddr(a1.reg(), FrameAddress { opcode: Opcode::Lea64, address: *a0 }));
            }
        }
        Opcode::Move => {
            if inst.args.len() == 2 {
                if is_spill_slot(code, a0) && a1.is_reg() {
                    if let Some(address) = state.address_for(a0) {
                        result.push(Alias::RegAddr(a1.reg(), address));
                    }
                } else if a0.is_reg() && is_spill_slot(code, a1) {
                    if let Some(address) = state.address_for(a0) {
                        result.push(Alias::SlotAddr(SlotAddr { slot: a1.stack_slot().0, address }));
                    }
                }
            }
            if a0.is_some_imm() {
                if a1.is_reg() {
                    result.push(Alias::RegConst(a1.reg(), a0.value()));
                } else if is_spill_slot(code, a1) {
                    result.push(Alias::SlotConst(SlotConst { slot: a1.stack_slot().0, constant: a0.value() }));
                }
            } else if is_spill_slot(code, a0) && a1.is_reg() {
                if let Some(constant) = state.constant_for(a0) {
                    result.push(Alias::RegConst(a1.reg(), constant));
                }
                result.push(Alias::RegSlot(RegSlot { reg: a1.reg(), slot: a0.stack_slot().0, mode: Mode::AllBits }));
            } else if a0.is_reg() && is_spill_slot(code, a1) {
                if let Some(constant) = state.constant_for(a0) {
                    result.push(Alias::SlotConst(SlotConst { slot: a1.stack_slot().0, constant }));
                }
                result.push(Alias::RegSlot(RegSlot { reg: a0.reg(), slot: a1.stack_slot().0, mode: Mode::AllBits }));
            }
        }
        Opcode::Move32 => {
            if a0.is_some_imm() {
                if a1.is_reg() {
                    result.push(Alias::RegConst(a1.reg(), a0.value() as u32 as i64));
                } else if is_spill_slot(code, a1) {
                    result.push(Alias::SlotConst(SlotConst { slot: a1.stack_slot().0, constant: a0.value() as u32 as i64 }));
                }
            } else if is_spill_slot(code, a0) && a1.is_reg() {
                if let Some(constant) = state.constant_for(a0) {
                    result.push(Alias::RegConst(a1.reg(), constant as u32 as i64));
                }
                result.push(Alias::RegSlot(RegSlot { reg: a1.reg(), slot: a0.stack_slot().0, mode: Mode::ZExt32 }));
            } else if a0.is_reg() && is_spill_slot(code, a1) {
                if let Some(constant) = state.constant_for(a0) {
                    result.push(Alias::SlotConst(SlotConst { slot: a1.stack_slot().0, constant: constant as i32 as i64 }));
                }
                result.push(Alias::RegSlot(RegSlot { reg: a0.reg(), slot: a1.stack_slot().0, mode: Mode::Match32 }));
            }
        }
        Opcode::MoveFloat => {
            if is_spill_slot(code, a0) && a1.is_reg() {
                result.push(Alias::RegSlot(RegSlot { reg: a1.reg(), slot: a0.stack_slot().0, mode: Mode::Match32 }));
            } else if a0.is_reg() && is_spill_slot(code, a1) {
                result.push(Alias::RegSlot(RegSlot { reg: a0.reg(), slot: a1.stack_slot().0, mode: Mode::Match32 }));
            }
        }
        Opcode::MoveDouble => {
            if is_spill_slot(code, a0) && a1.is_reg() {
                result.push(Alias::RegSlot(RegSlot { reg: a1.reg(), slot: a0.stack_slot().0, mode: Mode::AllBits }));
            } else if a0.is_reg() && is_spill_slot(code, a1) {
                result.push(Alias::RegSlot(RegSlot { reg: a0.reg(), slot: a1.stack_slot().0, mode: Mode::AllBits }));
            }
        }
        _ => {}
    }
    result
}

fn clobber_def_tmps(state: &mut State, arg: &Arg, role: Role, bank: Bank, width: Width, is_which_def: fn(Role) -> bool) {
    if !(is_which_def(role) || arg.is_pre_index() || arg.is_post_index()) {
        return;
    }
    if state.has_no_reg_alias() {
        return;
    }
    let mut copy = arg.clone();
    copy.for_each_tmp(role, bank, width, |tmp, refined_role, _, _| {
        if is_which_def(refined_role) && tmp.is_reg() {
            state.clobber_reg(tmp.reg());
        }
    });
}

fn clobber_defs(code: &Code, state: &mut State, prev_inst: Option<&Inst>, next_inst: Option<&Inst>) {
    let mut walk = |inst: Option<&Inst>, is_which_def: fn(Role) -> bool| {
        let Some(inst) = inst else {
            return;
        };
        inst.for_each_arg_ref(|arg, role, bank, width| {
            if is_which_def(role) && is_spill_slot(code, arg) {
                state.clobber_slot(arg.stack_slot().0);
            }
            clobber_def_tmps(state, arg, role, bank, width, is_which_def);
        });
    };
    walk(prev_inst, is_late_def);
    walk(next_inst, is_early_def);

    if let Some(prev) = prev_inst {
        if prev.kind.opcode == Opcode::Patch {
            prev.extra_clobbered_regs().for_each_with_width_and_preserved(|reg, _, _| state.clobber_reg(reg));
        }
    }
    if let Some(next) = next_inst {
        if next.kind.opcode == Opcode::Patch {
            next.extra_early_clobbered_regs().for_each_with_width_and_preserved(|reg, _, _| state.clobber_reg(reg));
        }
    }
}

fn clobber_all_defs(code: &Code, state: &mut State, inst: &Inst) {
    inst.for_each_arg_ref(|arg, role, bank, width| {
        if is_any_def(role) && is_spill_slot(code, arg) {
            state.clobber_slot(arg.stack_slot().0);
        }
        clobber_def_tmps(state, arg, role, bank, width, is_any_def);
    });
    if inst.kind.opcode == Opcode::Patch {
        inst.extra_early_clobbered_regs().for_each_with_width_and_preserved(|reg, _, _| state.clobber_reg(reg));
        inst.extra_clobbered_regs().for_each_with_width_and_preserved(|reg, _, _| state.clobber_reg(reg));
    }
}

fn add_inst_aliases(code: &Code, state: &mut State, inst: &Inst) {
    for alias in for_all_aliases(code, state, inst) {
        state.add_alias(alias);
    }
}

fn handle_arg(code: &Code, state: &State, arg: &mut Arg, role: Role, width: Width) -> bool {
    if !is_spill_slot(code, arg) {
        return false;
    }
    if !is_early_use(role) || is_any_def(role) {
        return false;
    }
    let slot = arg.stack_slot().0;
    if let Some(alias) = state.slot_aliases.get_reg_slot(slot) {
        return match width {
            Width::W64 => {
                if alias.mode != Mode::AllBits {
                    return false;
                }
                *arg = Arg::from(Tmp::from(alias.reg));
                true
            }
            Width::W32 => {
                *arg = Arg::from(Tmp::from(alias.reg));
                true
            }
            _ => false,
        };
    }
    if let Some(alias) = state.slot_aliases.get_slot_const(slot) {
        *arg = if Arg::is_valid_imm_form(alias.constant) { Arg::imm(alias.constant) } else { Arg::big_imm(alias.constant) };
        return true;
    }
    false
}

fn fix_inst(code: &Code, state: &State, inst: &mut Inst) {
    let should_live = !for_all_aliases(code, state, inst).iter().any(|alias| state.contains(alias));
    if !should_live {
        *inst = Inst::default();
        return;
    }

    let features = code.target_features();
    if inst.kind.opcode == Opcode::Move
        && inst.args[0].is_big_imm()
        && inst.args[1].is_reg()
        && is_valid_form_static(features, Opcode::Add64, &[ArgKind::Imm, ArgKind::Tmp, ArgKind::Tmp])
    {
        let my_value = inst.args[0].value() as u64;
        let my_dest = inst.args[1].reg();
        let mut regs = state.const_regs;
        while regs != 0 {
            let index = regs.trailing_zeros();
            regs &= regs - 1;
            let reg = Reg::from_index(index);
            let other_value = state.constants[index as usize] as u64;
            let delta = my_value.wrapping_sub(other_value) as i64;
            if Arg::is_valid_imm_form(delta) {
                if delta != 0 {
                    inst.kind = Opcode::Add64.into();
                    inst.args = vec![Arg::imm(delta), Arg::from(Tmp::from(reg)), Arg::from(Tmp::from(my_dest))];
                } else {
                    inst.kind = Opcode::Move.into();
                    inst.args = vec![Arg::from(Tmp::from(reg)), Arg::from(Tmp::from(my_dest))];
                }
                return;
            }
        }
        return;
    }

    if state.has_no_slot_alias() {
        return;
    }
    if inst.kind.opcode == Opcode::Move && inst.args.len() == 2 && is_spill_slot(code, &inst.args[0]) && inst.args[1].is_reg() {
        let slot = inst.args[0].stack_slot().0;
        if state.slot_aliases.get_reg_slot(slot).is_none() && state.slot_aliases.get_slot_const(slot).is_none() {
            if let Some(address) = state.slot_aliases.get_slot_addr(slot).map(|alias| alias.address) {
                let rematerialized = Inst::new(address.opcode, inst.origin, &[address.address, inst.args[1]]);
                if rematerialized.is_valid_form(features) {
                    *inst = rematerialized;
                    return;
                }
            }
        }
    }
    if !inst.args.iter().any(|arg| is_spill_slot(code, arg)) {
        return;
    }

    let inst_copy = inst.clone();
    let mut did_things = false;
    inst.for_each_arg(|arg, role, _, width| {
        did_things |= handle_arg(code, state, arg, role, width);
    });
    if !did_things || inst.is_valid_form(features) {
        return;
    }

    *inst = inst_copy;
    debug_assert!(inst.is_valid_form(features));
    let mut roles: Vec<(usize, Role, Width)> = Vec::new();
    inst.for_each_arg_index(&mut |index, role, _, width| roles.push((index, role, width)));
    for (index, role, width) in roles {
        let arg_copy = inst.args[index].clone();
        let mut arg = arg_copy.clone();
        handle_arg(code, state, &mut arg, role, width);
        inst.args[index] = arg;
        if !inst.is_valid_form(features) {
            inst.args[index] = arg_copy;
        }
    }
}

struct FixObviousSpills {
    at_head: Vec<State>,
    state: State,
}

impl FixObviousSpills {
    fn new(code: &Code) -> Self {
        let levels = SlotAliases::levels_for(code.stack_slots().len());
        FixObviousSpills { at_head: (0..code.size()).map(|_| State::new(levels)).collect(), state: State::new(levels) }
    }

    fn compute_aliases(&mut self, code: &Code) {
        let mut reverse_post_order: Vec<BlockId> = blocks_in_post_order(code);
        reverse_post_order.reverse();
        let num_in_order = reverse_post_order.len();
        if num_in_order == 0 {
            return;
        }
        let mut rpo_number = vec![0usize; code.size()];
        for (i, &b) in reverse_post_order.iter().enumerate() {
            rpo_number[code.block(b).index() as usize] = i;
        }

        let mut should_visit = vec![false; code.size().max(num_in_order)];
        let mut not_bottom = vec![false; code.size()];
        should_visit[0] = true;
        not_bottom[code.block(reverse_post_order[0]).index() as usize] = true;

        let mut cursor = 0usize;
        loop {
            while cursor < num_in_order && !should_visit[cursor] {
                cursor += 1;
            }
            if cursor >= num_in_order {
                break;
            }
            should_visit[cursor] = false;
            let b = reverse_post_order[cursor];
            let block = code.block(b);
            let block_index = block.index() as usize;
            self.state.assign(&self.at_head[block_index]);

            for inst in &block.insts {
                if !self.state.is_empty() {
                    clobber_all_defs(code, &mut self.state, inst);
                }
                add_inst_aliases(code, &mut self.state, inst);
            }

            self.state.sort();

            let mut next_cursor = cursor + 1;
            for successor in block.successor_blocks() {
                let successor_index = code.block(successor).index() as usize;
                let successor_position = rpo_number[successor_index];
                if not_bottom[successor_index] {
                    let changed = self.at_head[successor_index].merge(&self.state);
                    if changed {
                        should_visit[successor_position] = true;
                        next_cursor = next_cursor.min(successor_position);
                    }
                } else {
                    let copy = self.state.clone_state();
                    self.at_head[successor_index] = copy;
                    not_bottom[successor_index] = true;
                    should_visit[successor_position] = true;
                    next_cursor = next_cursor.min(successor_position);
                }
            }
            cursor = next_cursor;
        }
    }

    fn fix_code(&mut self, code: &mut Code) {
        for b in code.blocks() {
            let block_index = code.block(b).index() as usize;
            let (state, at_head) = (&mut self.state, &mut self.at_head);
            state.take_from(&mut at_head[block_index]);

            let mut removed_any = false;
            for inst_index in 0..code.block(b).size() {
                let mut inst = std::mem::take(&mut code.block_mut(b).insts[inst_index]);
                if self.state.is_empty() {
                    add_inst_aliases(code, &mut self.state, &inst);
                    code.block_mut(b).insts[inst_index] = inst;
                    continue;
                }
                clobber_defs(code, &mut self.state, None, Some(&inst));
                fix_inst(code, &self.state, &mut inst);
                clobber_defs(code, &mut self.state, Some(&inst), None);
                add_inst_aliases(code, &mut self.state, &inst);
                removed_any |= !inst.is_set();
                code.block_mut(b).insts[inst_index] = inst;
            }
            if removed_any {
                code.block_mut(b).insts.retain(|inst| inst.is_set());
            }
        }
    }
}

pub fn fix_obvious_spills(code: &mut Code) {
    code.set_last_phase_name("fixObviousSpills");
    let mut phase = FixObviousSpills::new(code);
    phase.compute_aliases(code);
    phase.fix_code(code);
}
