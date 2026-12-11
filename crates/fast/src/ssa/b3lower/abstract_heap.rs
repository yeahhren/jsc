// Ported from JavaScriptCore ftl/FTLAbstractHeap.h, ftl/FTLAbstractHeap.cpp, ftl/FTLAbstractHeapRepository.h, ftl/FTLAbstractHeapRepository.cpp and ftl/FTLTypedPointer.h, BSD-2-Clause, Copyright Apple Inc.
use overture_b3::{HeapRange, ValueId};
use overture_engine::layout::Layout;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct HeapId(pub u32);

pub struct AbstractHeap {
    parent: Option<HeapId>,
    heap_name: String,
    offset: i32,
    children: Vec<HeapId>,
    range: HeapRange,
}

impl AbstractHeap {
    pub fn parent(&self) -> Option<HeapId> {
        self.parent
    }
    pub fn heap_name(&self) -> &str {
        &self.heap_name
    }
    pub fn offset(&self) -> i32 {
        self.offset
    }
    pub fn range(&self) -> HeapRange {
        self.range
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TypedPointer {
    pub heap: HeapId,
    pub value: ValueId,
    pub offset: i32,
}

impl TypedPointer {
    pub fn new(heap: HeapId, value: ValueId, offset: i32) -> TypedPointer {
        TypedPointer { heap, value, offset }
    }
    pub fn heap(&self) -> HeapId {
        self.heap
    }
    pub fn value(&self) -> ValueId {
        self.value
    }
}

macro_rules! object_fields {
    ($($field:ident),*) => {
        pub struct ObjectFields {
            $(pub $field: HeapId,)*
        }

        impl ObjectFields {
            fn create(repo: &mut AbstractHeapRepository, parent: HeapId, layout: Option<&Layout>) -> ObjectFields {
                ObjectFields {
                    $($field: repo.new_heap(Some(parent), concat!("JSObject_", stringify!($field)), layout.map(|l| l.$field as i32).unwrap_or(0)),)*
                }
            }
        }
    };
}

object_fields!(shape, vals_ptr, vals_len, vals_cap, dict, gen, env_vars_ptr, env_parent, elems_ptr, elems_len, elems_cap, elems_kind, array, plain, named, extensible, proto, has_ro, sparse);

pub struct AbstractHeapRepository {
    heaps: Vec<AbstractHeap>,
    pub root: HeapId,
    pub absolute: HeapId,
    pub stack: HeapId,
    pub vm: HeapId,
    pub inline_caches: HeapId,
    pub frame: HeapId,
    pub object: HeapId,
    pub properties: HeapId,
    pub indexed_properties: HeapId,
    pub string_meta: HeapId,
    pub string_data: HeapId,
    pub fields: Option<ObjectFields>,
}

impl AbstractHeapRepository {
    pub fn new(layout: Option<&Layout>) -> AbstractHeapRepository {
        let mut repo = AbstractHeapRepository {
            heaps: Vec::new(),
            root: HeapId(0),
            absolute: HeapId(0),
            stack: HeapId(0),
            vm: HeapId(0),
            inline_caches: HeapId(0),
            frame: HeapId(0),
            object: HeapId(0),
            properties: HeapId(0),
            indexed_properties: HeapId(0),
            string_meta: HeapId(0),
            string_data: HeapId(0),
            fields: None,
        };
        let root = repo.new_heap(None, "jscRoot", 0);
        repo.root = root;
        repo.absolute = repo.new_heap(Some(root), "absolute", 0);
        repo.stack = repo.new_heap(Some(root), "stack", 0);
        repo.vm = repo.new_heap(Some(root), "VM", 0);
        repo.inline_caches = repo.new_heap(Some(root), "inlineCaches", 0);
        repo.frame = repo.new_heap(Some(root), "frame", 0);
        repo.object = repo.new_heap(Some(root), "JSObject", 0);
        let object = repo.object;
        let fields = ObjectFields::create(&mut repo, object, layout);
        repo.fields = Some(fields);
        repo.properties = repo.new_heap(Some(root), "properties", 0);
        repo.indexed_properties = repo.new_heap(Some(root), "indexedProperties", 0);
        repo.string_meta = repo.new_heap(Some(root), "JSString_meta", overture_engine::string::META_OFF);
        repo.string_data = repo.new_heap(Some(root), "JSString_data", 0);
        repo.compute_ranges_and_decorate_instructions();
        repo
    }

    pub fn new_heap(&mut self, parent: Option<HeapId>, heap_name: &str, offset: i32) -> HeapId {
        let id = HeapId(self.heaps.len() as u32);
        self.heaps.push(AbstractHeap { parent, heap_name: heap_name.to_string(), offset, children: Vec::new(), range: HeapRange::empty() });
        if let Some(p) = parent {
            self.heaps[p.0 as usize].children.push(id);
        }
        id
    }

    pub fn heap(&self, id: HeapId) -> &AbstractHeap {
        &self.heaps[id.0 as usize]
    }

    pub fn range(&self, id: HeapId) -> HeapRange {
        self.heap(id).range
    }

    pub fn offset(&self, id: HeapId) -> i32 {
        self.heap(id).offset
    }

    pub fn field(&self, f: impl Fn(&ObjectFields) -> HeapId) -> HeapId {
        self.fields.as_ref().map(f).unwrap_or(self.object)
    }

    pub fn is_subtype_of(&self, mut id: HeapId, other: HeapId) -> bool {
        loop {
            if id == other {
                return true;
            }
            match self.heap(id).parent {
                Some(p) => id = p,
                None => return false,
            }
        }
    }

    fn compute(&mut self, id: HeapId, begin: u64) {
        let children = self.heaps[id.0 as usize].children.clone();
        if children.is_empty() {
            self.heaps[id.0 as usize].range = HeapRange::single(begin);
            return;
        }
        let mut current = begin;
        for child in children {
            self.compute(child, current);
            current = self.heaps[child.0 as usize].range.end();
        }
        self.heaps[id.0 as usize].range = HeapRange::new(begin, current);
    }

    pub fn compute_ranges_and_decorate_instructions(&mut self) {
        let root = self.root;
        self.compute(root, 0);
    }
}
