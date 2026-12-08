//! Convenience wrappers of the datatypes defined in schema.capnp.

use crate::Result;
use crate::dynamic_value;
use crate::introspect::{
    self, RawBrandedStructSchema, RawCapabilitySchema, RawEnumSchema, TypeVariant,
};
use crate::private::layout;
use crate::schema_capnp::{annotation, enumerant, field, node};
use crate::struct_list;
use crate::traits::{IndexMove, ListIter, ShortListIter};

#[cfg(feature = "alloc")]
use crate::message::Reader;
#[cfg(feature = "std")]
use std::collections::hash_map::HashMap;
#[cfg(feature = "std")]
use std::sync::{Arc, LazyLock, Weak, atomic};

#[cfg(all(feature = "std", feature = "alloc"))]
// Builds introspection information at runtime to allow building a StructSchema
pub struct DynamicSchema {
    _msg: Box<dyn core::any::Any>,
    scopes: HashMap<(u64, String), u64>,
    // This must never have non-weak refs to it other than this one
    // or dropping DynamicSchema will panic
    // so never expose this directly or clone it
    nodes: Arc<HashMap<u64, TypeVariant>>,
    token: DynamicSchemaToken,
    files: HashMap<String, u64>,
}

#[cfg(all(feature = "std", feature = "alloc"))]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DynamicSchemaError {
    /// Schema token not present in schema registry
    TokenNotPresent,

    /// Could not find type id
    TypeIdNotFound(u64),

    /// Not a file in this DynamicSchema
    FileNotFound(String),

    /// Cannot infer root because this DynamicSchema set has more than one file
    InferenceFailed,

    /// This DynamicSchema set has no files.
    EmptySchema,

    /// Provided key was not in scope
    InvalidKey(String),

    // Invalid scope
    InvalidScope,

    /// Internal error during child lookup
    InternalFailure,
}

#[cfg(all(feature = "std", feature = "alloc"))]
impl ::std::error::Error for DynamicSchemaError {}

#[cfg(all(feature = "std", feature = "alloc"))]
impl core::fmt::Display for DynamicSchemaError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TokenNotPresent => f.write_str("Schema token not present in schema registry"),
            Self::TypeIdNotFound(id) => write!(f, "Could not find type id {id}"),
            Self::FileNotFound(path) => write!(f, "{path} is not a file in this DynamicSchema"),
            Self::InferenceFailed => f.write_str(
                "Cannot infer root because this DynamicSchema set has more than one file",
            ),
            Self::EmptySchema => f.write_str("This DynamicSchema set has no files"),
            Self::InvalidKey(k) => write!(f, "{k} was not in scope"),
            Self::InvalidScope => f.write_str("Invalid scope"),
            Self::InternalFailure => f.write_str("Internal error during child lookup"),
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct DynamicSchemaToken(u64);

#[cfg(all(feature = "std", feature = "alloc"))]
impl DynamicSchemaToken {
    fn new() -> Self {
        static COUNTER: atomic::AtomicU64 = atomic::AtomicU64::new(0);
        match COUNTER.fetch_add(1, atomic::Ordering::Relaxed) {
            u64::MAX => panic!("DynamicSchemaToken counter overflow"),
            count => Self(count),
        }
    }

    pub fn try_as_ref(&self) -> Option<impl AsRef<HashMap<u64, TypeVariant>>> {
        get_registry().get(self).and_then(|w| w.upgrade())
    }
}

#[cfg(all(feature = "std", feature = "alloc"))]
struct DynamicSchemaRegistry {
    schemas: papaya::HashMap<DynamicSchemaToken, Weak<HashMap<u64, TypeVariant>>>,
}

#[cfg(all(feature = "std", feature = "alloc"))]
impl DynamicSchemaRegistry {
    fn insert(&self, token: DynamicSchemaToken, schema: Weak<HashMap<u64, TypeVariant>>) {
        self.schemas.pin().insert(token, schema);
    }

    fn get(&self, token: &DynamicSchemaToken) -> Option<Weak<HashMap<u64, TypeVariant>>> {
        self.schemas.pin().get(token).cloned()
    }

    fn remove(&self, token: &DynamicSchemaToken) {
        self.schemas.pin().remove(token);
    }
}

#[cfg(all(feature = "std", feature = "alloc"))]
static REGISTRY: LazyLock<DynamicSchemaRegistry> = LazyLock::new(|| DynamicSchemaRegistry {
    schemas: papaya::HashMap::new(),
});

#[cfg(all(feature = "std", feature = "alloc"))]
fn get_registry() -> &'static DynamicSchemaRegistry {
    &REGISTRY
}

#[cfg(all(feature = "std", feature = "alloc"))]
fn get_type_variant(
    token: &DynamicSchemaToken,
    id: u64,
) -> std::result::Result<TypeVariant, DynamicSchemaError> {
    let hash = token
        .try_as_ref()
        .ok_or(DynamicSchemaError::TokenNotPresent)?;

    Ok(*hash
        .as_ref()
        .get(&id)
        .ok_or(DynamicSchemaError::TypeIdNotFound(id))?)
}

#[unsafe(no_mangle)]
#[inline(never)]
fn dynamic_field_marker(_: u16) -> crate::introspect::Type {
    panic!("dynamic_field_marker should never be called!");
}

#[unsafe(no_mangle)]
#[inline(never)]
pub fn dynamic_struct_marker(_: u16) -> crate::introspect::Type {
    panic!("dynamic_struct_marker should never be called!");
}

#[unsafe(no_mangle)]
#[inline(never)]
fn dynamic_annotation_marker(_: Option<u16>, _: u32) -> crate::introspect::Type {
    panic!("dynamic_annotation_marker should never be called!");
}

#[cfg(all(feature = "std", feature = "alloc"))]
impl DynamicSchema {
    fn get_field_name(field: crate::schema_capnp::field::Reader<'_>) -> crate::Result<&str> {
        Ok(field.get_name()?.to_str()?)
    }

    pub fn get_enumerant_name(
        enumerant: crate::schema_capnp::enumerant::Reader<'_>,
    ) -> crate::Result<&str> {
        Ok(enumerant.get_name()?.to_str()?)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn get_indexes(
        st: crate::schema_capnp::node::struct_::Reader,
    ) -> (&'static mut [u16], &'static mut [u16], &'static mut [u16]) {
        let mut union_member_indexes = vec![];
        let mut nonunion_member_indexes = vec![];
        for (index, field) in st.get_fields().unwrap().iter().enumerate() {
            let disc = field.get_discriminant_value();
            if disc == crate::schema_capnp::field::NO_DISCRIMINANT {
                nonunion_member_indexes.push(index as u16);
            } else {
                union_member_indexes.push((disc, index as u16));
            }
        }
        union_member_indexes.sort();
        let members_by_discriminant: Vec<u16> =
            union_member_indexes.iter().map(|(_, d)| *d).collect();
        let nonunion_member_indexes: &'static mut [u16] =
            Box::leak(nonunion_member_indexes.into_boxed_slice());
        let members_by_discriminant: &'static mut [u16] =
            Box::leak(members_by_discriminant.into_boxed_slice());

        let mut members_by_name = Vec::new();
        for (index, field) in st.get_fields().unwrap().iter().enumerate() {
            if let Ok(name) = Self::get_field_name(field) {
                members_by_name.push((name, index as u16));
            }
        }
        members_by_name.sort_by_key(|k| k.0);
        let members_by_name: Vec<u16> = members_by_name.iter().map(|(_, d)| *d).collect();

        let members_by_name: &'static mut [u16] = Box::leak(members_by_name.into_boxed_slice());

        (
            nonunion_member_indexes,
            members_by_discriminant,
            members_by_name,
        )
    }

    // Capnproto-rust doesn't believe in lifetimes so we get to do manual memory management! IN RUST!
    fn leak_chunk<R: crate::traits::Owned, T: crate::traits::SetterInput<R>>(
        value: T,
        total_size: crate::MessageSize,
    ) -> Result<&'static mut [crate::Word]> {
        #[allow(clippy::cast_possible_truncation)]
        let allocator = crate::message::HeapAllocator::new()
            .first_segment_words(total_size.word_count as u32 + 1);
        let mut message = crate::message::Builder::new(allocator);
        message.set_root(value)?;
        let segment = message.get_segments_for_output()[0];
        if !segment.len().is_multiple_of(8) {
            panic!("Segment invalid size!");
        }
        let boxed = unsafe {
            let p = std::alloc::alloc(std::alloc::Layout::from_size_align_unchecked(
                segment.len(),
                8,
            ));
            std::slice::from_raw_parts_mut(p, segment.len()).copy_from_slice(segment);
            Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                p as *mut crate::Word,
                segment.len() / 8,
            ))
        };
        Ok(Box::leak(boxed))
    }

    fn process_node(
        nodes: &mut HashMap<u64, TypeVariant>,
        id: u64,
        scopes: &mut HashMap<(u64, String), u64>,
        node_map: &HashMap<u64, crate::schema_capnp::node::Reader>,
        token: DynamicSchemaToken,
    ) -> Result<()> {
        let node = &node_map[&id];

        for nested in node.get_nested_nodes()? {
            scopes.insert((id, nested.get_name()?.to_string()?), nested.get_id());
        }

        match node.which()? {
            node::File(()) => {
                // do nothing
            }
            node::Struct(st) => {
                // Deliberately leak these, intended to be cleaned up in DynamicSchema's Drop
                // if we encounter an error after creating these but before the DynamicSchema is created
                // these leak forever :(

                let leak = Self::leak_chunk(*node, node.total_size()?)?;
                let (nonunion_member_indexes, members_by_discriminant, members_by_name) =
                    Self::get_indexes(st);

                let arena = Box::new(crate::private::arena::GeneratedCodeArena::new(leak));
                let raw = Box::leak(Box::new(introspect::RawStructSchema {
                    arena: Box::leak(arena),
                    nonunion_members: nonunion_member_indexes,
                    members_by_discriminant,
                    members_by_name,
                }));

                let schema = crate::introspect::RawBrandedStructSchema {
                    generic: raw,
                    field_types: dynamic_field_marker,
                    annotation_types: dynamic_annotation_marker,
                    type_id: Err(token),
                };

                nodes.insert(id, TypeVariant::Struct(schema));
            }
            node::Const(c) => {
                match c.get_type()?.which()? {
                    crate::schema_capnp::type_::Which::Void(_) => {
                        nodes.insert(id, TypeVariant::Void)
                    }
                    crate::schema_capnp::type_::Which::Bool(_) => {
                        nodes.insert(id, TypeVariant::Bool)
                    }
                    crate::schema_capnp::type_::Which::Int8(_) => {
                        nodes.insert(id, TypeVariant::Int8)
                    }
                    crate::schema_capnp::type_::Which::Int16(_) => {
                        nodes.insert(id, TypeVariant::Int16)
                    }
                    crate::schema_capnp::type_::Which::Int32(_) => {
                        nodes.insert(id, TypeVariant::Int32)
                    }
                    crate::schema_capnp::type_::Which::Int64(_) => {
                        nodes.insert(id, TypeVariant::Int64)
                    }
                    crate::schema_capnp::type_::Which::Uint8(_) => {
                        nodes.insert(id, TypeVariant::UInt8)
                    }
                    crate::schema_capnp::type_::Which::Uint16(_) => {
                        nodes.insert(id, TypeVariant::UInt16)
                    }
                    crate::schema_capnp::type_::Which::Uint32(_) => {
                        nodes.insert(id, TypeVariant::UInt32)
                    }
                    crate::schema_capnp::type_::Which::Uint64(_) => {
                        nodes.insert(id, TypeVariant::UInt64)
                    }
                    crate::schema_capnp::type_::Which::Float32(_) => {
                        nodes.insert(id, TypeVariant::Float32)
                    }
                    crate::schema_capnp::type_::Which::Float64(_) => {
                        nodes.insert(id, TypeVariant::Float64)
                    }
                    crate::schema_capnp::type_::Which::Text(_) => {
                        nodes.insert(id, TypeVariant::Text)
                    }
                    crate::schema_capnp::type_::Which::Data(_) => {
                        nodes.insert(id, TypeVariant::Data)
                    }
                    crate::schema_capnp::type_::Which::List(_) => todo!(),
                    crate::schema_capnp::type_::Which::Enum(_) => todo!(),
                    crate::schema_capnp::type_::Which::Struct(_) => todo!(),
                    crate::schema_capnp::type_::Which::Interface(_) => todo!(),
                    crate::schema_capnp::type_::Which::AnyPointer(_) => {
                        nodes.insert(id, TypeVariant::AnyPointer)
                    }
                };
            }
            node::Annotation(_) => {
                // Because annotations do not add a type to the nodes hashmap, and AnnotationList relies on reading the actual
                // encoded node for everything other than the type, we don't actually need to do anything with an annotation node.
            }
            node::Enum(_) => {
                let leak = Self::leak_chunk(*node, node.total_size()?)?;
                let arena = Box::new(crate::private::arena::GeneratedCodeArena::new(leak));
                nodes.insert(
                    id,
                    TypeVariant::Enum(RawEnumSchema {
                        arena: Box::leak(arena),
                        annotation_types: dynamic_annotation_marker,
                    }),
                );
            }
            node::Interface(_) => {
                let leak = Self::leak_chunk(*node, node.total_size()?)?;
                let arena = Box::new(crate::private::arena::GeneratedCodeArena::new(leak));
                nodes.insert(
                    id,
                    TypeVariant::Capability(RawCapabilitySchema {
                        arena: Box::leak(arena),
                        params_types: dynamic_struct_marker,
                        result_types: dynamic_struct_marker,
                        token: Some(token),
                    }),
                );
            }
        }

        Ok(())
    }

    pub fn new<S: crate::message::ReaderSegments + 'static>(msg: Reader<S>) -> Result<Self> {
        // Box the message so it's memory location is pinned.
        let msg = Box::new(msg);

        let mut scopes = HashMap::new();
        let mut node_parents = HashMap::new();
        let token = DynamicSchemaToken::new();

        let mut nodes = HashMap::new();
        let request: crate::schema_capnp::code_generator_request::Reader = msg.get_root()?;
        let mut node_map: HashMap<u64, crate::schema_capnp::node::Reader> = HashMap::new();

        for node in request.get_nodes()? {
            node_map.insert(node.get_id(), node);
            node_parents.insert(node.get_id(), node.get_scope_id());
        }

        // Fix up "anonymous" method params and results scopes.
        for node in request.get_nodes()? {
            if let Ok(crate::schema_capnp::node::Interface(interface_reader)) = node.which() {
                for method in interface_reader.get_methods()? {
                    let param_struct_type = method.get_param_struct_type();
                    if node_parents.get(&param_struct_type) == Some(&0) {
                        node_parents.insert(param_struct_type, node.get_id());
                    }
                    let result_struct_type = method.get_result_struct_type();
                    if node_parents.get(&result_struct_type) == Some(&0) {
                        node_parents.insert(result_struct_type, node.get_id());
                    }
                }
            }
        }

        // Fix up imported files
        let mut files = HashMap::new();
        for requested_file in request.get_requested_files()? {
            let id = requested_file.get_id();
            files.insert(requested_file.get_filename()?.to_string()?, id);

            for import in requested_file.get_imports()? {
                let import_id = import.get_id();
                if node_parents.get(&import_id) == Some(&0) {
                    node_parents.insert(import_id, id);
                }
                scopes.insert((id, import.get_name()?.to_string()?), import_id);
            }
        }

        for node in request.get_nodes()? {
            Self::process_node(&mut nodes, node.get_id(), &mut scopes, &node_map, token)?;
        }

        let this = Self {
            _msg: msg,
            scopes,
            nodes: Arc::new(nodes),
            files,
            token,
        };

        // Register the weak reference in the registry after creating DynamicSchema
        // because its Drop is responsible for cleaning up the registry
        get_registry().insert(token, Arc::downgrade(&this.nodes));

        Ok(this)
    }

    pub fn get_type_by_id(&self, id: u64) -> Option<&TypeVariant> {
        self.nodes.get(&id)
    }

    pub fn get_files(&self) -> std::collections::hash_map::Keys<'_, String, u64> {
        self.files.keys()
    }

    pub fn get_type_by_scope(
        &self,
        scope: &[impl AsRef<str>],
        file: Option<&str>,
    ) -> std::result::Result<&TypeVariant, DynamicSchemaError> {
        let mut parent = if let Some(f) = file {
            *self
                .files
                .get(f)
                .ok_or(DynamicSchemaError::FileNotFound(f.to_string()))?
        } else if self.files.len() > 1 {
            return Err(DynamicSchemaError::InferenceFailed);
        } else {
            *self
                .files
                .values()
                .next()
                .ok_or(DynamicSchemaError::EmptySchema)?
        };
        let mut result = None;

        for name in scope {
            let key = &(parent, name.as_ref().to_string());
            result = self.scopes.get(key);
            parent = *result.ok_or(DynamicSchemaError::InvalidKey(key.1.clone()))?;
        }

        self.nodes
            .get(result.ok_or(DynamicSchemaError::InvalidScope)?)
            .ok_or(DynamicSchemaError::InternalFailure)
    }
}

#[cfg(all(feature = "std", feature = "alloc"))]
impl std::ops::Drop for DynamicSchema {
    fn drop(&mut self) {
        // SAFETY: this Drop implementation is invalid to call if
        // any of the refs freed via free_as_box_and_poison in nodes were not
        // originally created from a Box
        // If self.nodes was ever cloned this drop will panic.

        // To clean up our mess of memory we have to iterate through all our types
        // and start re-capturing the raw pointers into boxes, like trying to herd
        // a bunch of extremely unsafe squirrels that got loose.

        // schema token is no longer valid as soon as we start dropping
        get_registry().remove(&self.token);

        let nodes = core::mem::replace(&mut self.nodes, Arc::new(Default::default()));
        let mut nodes = Arc::<_>::into_inner(nodes)
            .expect("DynamicSchema.nodes is expected to be the only strong ref");

        fn free_as_box<T: ?Sized>(val: &mut &&T) {
            // SAFETY: We're assuming that this pointer was originally created from a Box
            // and hasn't already been freed
            // and isn't still used anywhere (but we can't prevent that because it was in a public ref field)
            // If any assumption is violated, this operation is undefined behavior.
            // this is kinda UB already even if these assumptions hold
            // because leaving a ref to freed space live is not allowed
            // and miri test will probably screm
            // so maybe we should just leak it forever how bad could it be
            unsafe {
                assert!(
                    (*val as *const &T).cast::<()>() as usize != 0,
                    "free_as_box: null ptr to {} has val {:#?}",
                    std::any::type_name::<T>(),
                    (*val as *const &T),
                );
                assert!(
                    (*val as *const &T).is_aligned(),
                    "free_as_box: not aligned ptr to {} has val {:#?}",
                    std::any::type_name::<T>(),
                    (*val as *const &T),
                );
                assert!(
                    !std::ptr::eq(*val, std::ptr::dangling()),
                    "free_as_box: already freed ptr to {} has val {:#?}",
                    std::any::type_name::<T>(),
                    (*val as *const &T),
                );
                drop(Box::from_raw((**val) as *const T as *mut T));
                *val = &*std::ptr::dangling();
            }
        }

        for v in nodes.values_mut() {
            match v {
                TypeVariant::Struct(s) => {
                    free_as_box(&mut &s.generic.arena.words);
                    free_as_box(&mut &s.generic.arena);
                    free_as_box(&mut &s.generic.members_by_discriminant);
                    free_as_box(&mut &s.generic.members_by_name);
                    free_as_box(&mut &s.generic.nonunion_members);
                    free_as_box(&mut &s.generic);
                }
                TypeVariant::Enum(e) => {
                    free_as_box(&mut &e.arena.words);
                    free_as_box(&mut &e.arena);
                }
                TypeVariant::Capability(c) => {
                    free_as_box(&mut &c.arena.words);
                    free_as_box(&mut &c.arena);
                }
                TypeVariant::List(_) => todo!(),
                _ => (), // do nothing unless it's something we allocated memory for
            }
        }
    }
}

/// A struct node, with generics applied.
#[derive(Clone, Copy)]
pub struct StructSchema {
    pub(crate) raw: RawBrandedStructSchema,
    pub(crate) proto: node::Reader<'static>,
}

impl StructSchema {
    pub fn new(raw: RawBrandedStructSchema) -> Self {
        let proto = crate::any_pointer::Reader::new(
            layout::PointerReader::get_root_from_arena(raw.generic.arena).unwrap(),
        )
        .get_as()
        .unwrap();
        Self { raw, proto }
    }

    pub fn get_proto(&self) -> node::Reader<'static> {
        self.proto
    }

    pub fn get_fields(self) -> crate::Result<FieldList> {
        if let node::Struct(s) = self.proto.which()? {
            Ok(FieldList {
                fields: s.get_fields()?,
                parent: self,
            })
        } else {
            panic!()
        }
    }

    pub fn get_field_by_discriminant(self, discriminant: u16) -> Result<Option<Field>> {
        match self
            .raw
            .generic
            .members_by_discriminant
            .get(discriminant as usize)
        {
            None => Ok(None),
            Some(&idx) => Ok(Some(self.get_fields()?.get(idx))),
        }
    }

    /// Looks up a field by name using binary search. Returns `None` if no matching field is found.
    pub fn find_field_by_name(&self, name: &str) -> Result<Option<Field>> {
        let fields = self.get_fields()?;
        let mut lower: usize = 0;
        let mut upper: usize = self.raw.generic.members_by_name.len();

        while lower < upper {
            let mid: usize = (lower + upper) / 2;
            let candidate_index = self.raw.generic.members_by_name[mid];
            let candidate_name = fields.fields.get(candidate_index as u32).get_name()?;

            use core::cmp::Ordering;
            match (&name).partial_cmp(&candidate_name) {
                Some(Ordering::Equal) => return Ok(Some(fields.get(candidate_index))),
                Some(Ordering::Greater) => lower = mid + 1,
                Some(Ordering::Less) => upper = mid,
                None => unreachable!(),
            }
        }
        Ok(None)
    }

    /// Like `find_field_by_name()`, but returns an error if the field is not found.
    pub fn get_field_by_name(&self, name: &str) -> Result<Field> {
        if let Some(field) = self.find_field_by_name(name)? {
            Ok(field)
        } else {
            let mut error = crate::Error::from_kind(crate::ErrorKind::FieldNotFound);
            write!(error, "{name}");
            Err(error)
        }
    }

    pub fn get_union_fields(self) -> Result<FieldSubset> {
        if let node::Struct(s) = self.proto.which()? {
            Ok(FieldSubset {
                fields: s.get_fields()?,
                indices: self.raw.generic.members_by_discriminant,
                parent: self,
            })
        } else {
            panic!()
        }
    }

    pub fn get_non_union_fields(self) -> Result<FieldSubset> {
        if let node::Struct(s) = self.proto.which()? {
            Ok(FieldSubset {
                fields: s.get_fields()?,
                indices: self.raw.generic.nonunion_members,
                parent: self,
            })
        } else {
            panic!()
        }
    }

    pub fn get_annotations(self) -> Result<AnnotationList> {
        Ok(AnnotationList {
            annotations: self.proto.get_annotations()?,
            child_index: None,
            get_annotation_type: self.raw.annotation_types,
        })
    }

    #[cfg(all(feature = "std", feature = "alloc"))]
    fn resolve_type_reader(
        reader: &crate::schema_capnp::type_::Reader,
        token: DynamicSchemaToken,
    ) -> Result<TypeVariant> {
        Ok(match reader.which()? {
            crate::schema_capnp::type_::Which::Void(_) => TypeVariant::Void,
            crate::schema_capnp::type_::Which::Bool(_) => TypeVariant::Bool,
            crate::schema_capnp::type_::Which::Int8(_) => TypeVariant::Int8,
            crate::schema_capnp::type_::Which::Int16(_) => TypeVariant::Int16,
            crate::schema_capnp::type_::Which::Int32(_) => TypeVariant::Int32,
            crate::schema_capnp::type_::Which::Int64(_) => TypeVariant::Int64,
            crate::schema_capnp::type_::Which::Uint8(_) => TypeVariant::UInt8,
            crate::schema_capnp::type_::Which::Uint16(_) => TypeVariant::UInt16,
            crate::schema_capnp::type_::Which::Uint32(_) => TypeVariant::UInt32,
            crate::schema_capnp::type_::Which::Uint64(_) => TypeVariant::UInt64,
            crate::schema_capnp::type_::Which::Float32(_) => TypeVariant::Float32,
            crate::schema_capnp::type_::Which::Float64(_) => TypeVariant::Float64,
            crate::schema_capnp::type_::Which::Text(_) => TypeVariant::Text,
            crate::schema_capnp::type_::Which::Data(_) => TypeVariant::Data,
            crate::schema_capnp::type_::Which::AnyPointer(_) => TypeVariant::AnyPointer,
            crate::schema_capnp::type_::Which::List(r) => {
                TypeVariant::List(Self::resolve_type_reader(&r.get_element_type()?, token)?.into())
            }
            crate::schema_capnp::type_::Which::Enum(r) => get_type_variant(&token, r.get_type_id())
                .map_err(|e| crate::Error::failed(e.to_string()))?,
            crate::schema_capnp::type_::Which::Struct(r) => {
                get_type_variant(&token, r.get_type_id())
                    .map_err(|e| crate::Error::failed(e.to_string()))?
            }
            crate::schema_capnp::type_::Which::Interface(r) => {
                get_type_variant(&token, r.get_type_id())
                    .map_err(|e| crate::Error::failed(e.to_string()))?
            }
        })
    }

    fn get_field_type(&self, idx: u16) -> crate::introspect::Type {
        #[allow(unpredictable_function_pointer_comparisons)]
        #[allow(clippy::cast_possible_truncation)]
        if self.raw.field_types == dynamic_field_marker {
            #[cfg(all(feature = "std", feature = "alloc"))]
            for (index, field) in self.get_fields().unwrap().fields.iter().enumerate() {
                if index as u16 == idx {
                    return match field.which().unwrap() {
                        field::Slot(slot) => Self::resolve_type_reader(
                            &slot.get_type().unwrap(),
                            self.raw
                                .type_id
                                .expect_err("Non-dynamic schema had dynamic_field_marker set!"),
                        )
                        .unwrap(),
                        field::Group(group) => {
                            let token = self
                                .raw
                                .type_id
                                .expect_err("Non-dynamic schema had dynamic_field_marker set!");
                            let variant = get_type_variant(&token, group.get_type_id()).unwrap();
                            match variant {
                                TypeVariant::Struct(s) => TypeVariant::Struct(s),
                                _ => panic!("Found group type that wasn't a struct"),
                            }
                        }
                    }
                    .into();
                }
            }

            panic!("Could not find type!");
        } else {
            (self.raw.field_types)(idx)
        }
    }
}

impl From<RawBrandedStructSchema> for StructSchema {
    fn from(rs: RawBrandedStructSchema) -> StructSchema {
        StructSchema::new(rs)
    }
}

impl ::core::cmp::PartialEq for StructSchema {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl ::core::cmp::Eq for StructSchema {}

impl ::core::hash::Hash for StructSchema {
    fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl ::core::fmt::Debug for StructSchema {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        // Two schemas with the same display name are unequal if their brandings
        // differ, so also include the type id.
        match self.proto.get_display_name().map(|n| n.to_str()) {
            Ok(Ok(name)) => write!(f, "StructSchema({name}, {:?})", self.raw.type_id),
            _ => write!(f, "StructSchema({:?})", self.raw),
        }
    }
}

/// A field of a struct, with generics applied.
#[derive(Clone, Copy)]
pub struct Field {
    proto: field::Reader<'static>,
    index: u16,
    ty: introspect::Type,
    pub(crate) parent: StructSchema,
}

impl Field {
    pub fn get_proto(self) -> field::Reader<'static> {
        self.proto
    }

    /*#[cfg(all(feature = "std", feature = "alloc"))]
    fn resolve_type_reader(
        reader: &crate::schema_capnp::type_::Reader,
        token: DynamicSchemaToken,
    ) -> Result<TypeVariant> {
        Ok(match reader.which()? {
            crate::schema_capnp::type_::Which::Void(_) => TypeVariant::Void,
            crate::schema_capnp::type_::Which::Bool(_) => TypeVariant::Bool,
            crate::schema_capnp::type_::Which::Int8(_) => TypeVariant::Int8,
            crate::schema_capnp::type_::Which::Int16(_) => TypeVariant::Int16,
            crate::schema_capnp::type_::Which::Int32(_) => TypeVariant::Int32,
            crate::schema_capnp::type_::Which::Int64(_) => TypeVariant::Int64,
            crate::schema_capnp::type_::Which::Uint8(_) => TypeVariant::UInt8,
            crate::schema_capnp::type_::Which::Uint16(_) => TypeVariant::UInt16,
            crate::schema_capnp::type_::Which::Uint32(_) => TypeVariant::UInt32,
            crate::schema_capnp::type_::Which::Uint64(_) => TypeVariant::UInt64,
            crate::schema_capnp::type_::Which::Float32(_) => TypeVariant::Float32,
            crate::schema_capnp::type_::Which::Float64(_) => TypeVariant::Float64,
            crate::schema_capnp::type_::Which::Text(_) => TypeVariant::Text,
            crate::schema_capnp::type_::Which::Data(_) => TypeVariant::Data,
            crate::schema_capnp::type_::Which::AnyPointer(_) => TypeVariant::AnyPointer,
            crate::schema_capnp::type_::Which::List(r) => {
                TypeVariant::List(Self::resolve_type_reader(&r.get_element_type()?, token)?.into())
            }
            crate::schema_capnp::type_::Which::Enum(r) => get_type_variant(&token, r.get_type_id())
                .map_err(|e| crate::Error::failed(e.to_string()))?,
            crate::schema_capnp::type_::Which::Struct(r) => {
                get_type_variant(&token, r.get_type_id())
                    .map_err(|e| crate::Error::failed(e.to_string()))?
            }
            crate::schema_capnp::type_::Which::Interface(r) => {
                get_type_variant(&token, r.get_type_id())
                    .map_err(|e| crate::Error::failed(e.to_string()))?
            }
        })
    }*/

    pub fn get_type(&self) -> introspect::Type {
        self.ty
    }

    pub fn get_index(&self) -> u16 {
        self.index
    }

    pub fn get_annotations(self) -> Result<AnnotationList> {
        Ok(AnnotationList {
            annotations: self.proto.get_annotations()?,
            child_index: Some(self.index),
            get_annotation_type: self.parent.raw.annotation_types,
        })
    }
}

impl ::core::cmp::PartialEq for Field {
    fn eq(&self, other: &Self) -> bool {
        self.parent == other.parent && self.index == other.index
    }
}
impl ::core::cmp::Eq for Field {}
impl ::core::hash::Hash for Field {
    fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
        self.parent.hash(state);
        self.index.hash(state);
    }
}

impl ::core::fmt::Debug for Field {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        match self.proto.get_name().map(|n| n.to_str()) {
            Ok(Ok(name)) => write!(f, "Field({name}, {:?})", self.parent),
            _ => write!(f, "Field(index {}, {:?})", self.index, self.parent),
        }
    }
}

/// A list of fields of a struct, with generics applied.
#[derive(Clone, Copy)]
pub struct FieldList {
    pub(crate) fields: crate::struct_list::Reader<'static, field::Owned>,
    pub(crate) parent: StructSchema,
}

impl FieldList {
    pub fn len(&self) -> u16 {
        self.fields.len().try_into().unwrap()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(self, index: u16) -> Field {
        Field {
            proto: self.fields.get(index as u32),
            index,
            ty: self.parent.get_field_type(index),
            parent: self.parent,
        }
    }

    pub fn iter(self) -> ShortListIter<Self, Field> {
        ShortListIter::new(self, self.len())
    }
}

impl IndexMove<u16, Field> for FieldList {
    fn index_move(&self, index: u16) -> Field {
        self.get(index)
    }
}

impl ::core::iter::IntoIterator for FieldList {
    type Item = Field;
    type IntoIter = ShortListIter<FieldList, Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A list of a subset of fields of a struct, with generics applied.
#[derive(Clone, Copy)]
pub struct FieldSubset {
    fields: struct_list::Reader<'static, field::Owned>,
    indices: &'static [u16],
    parent: StructSchema,
}

impl FieldSubset {
    pub fn len(&self) -> u16 {
        self.indices.len().try_into().unwrap()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(self, index: u16) -> Field {
        let index = self.indices[index as usize];
        Field {
            proto: self.fields.get(index as u32),
            index,
            ty: self.parent.get_field_type(index),
            parent: self.parent,
        }
    }

    pub fn iter(self) -> ShortListIter<Self, Field> {
        ShortListIter::new(self, self.len())
    }
}

impl IndexMove<u16, Field> for FieldSubset {
    fn index_move(&self, index: u16) -> Field {
        self.get(index)
    }
}

impl ::core::iter::IntoIterator for FieldSubset {
    type Item = Field;
    type IntoIter = ShortListIter<FieldSubset, Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// An enum, with generics applied. (Generics may affect types of annotations.)
#[derive(Clone, Copy)]
pub struct EnumSchema {
    pub(crate) raw: RawEnumSchema,
    pub(crate) proto: node::Reader<'static>,
}

impl EnumSchema {
    pub fn new(raw: RawEnumSchema) -> Self {
        let proto = crate::any_pointer::Reader::new(
            layout::PointerReader::get_root_from_arena(raw.arena).unwrap(),
        )
        .get_as()
        .unwrap();
        Self { raw, proto }
    }

    pub fn get_proto(self) -> node::Reader<'static> {
        self.proto
    }

    pub fn get_enumerants(self) -> crate::Result<EnumerantList> {
        if let node::Enum(s) = self.proto.which()? {
            Ok(EnumerantList {
                enumerants: s.get_enumerants()?,
                parent: self,
            })
        } else {
            panic!()
        }
    }

    pub fn get_annotations(self) -> Result<AnnotationList> {
        Ok(AnnotationList {
            annotations: self.proto.get_annotations()?,
            child_index: None,
            get_annotation_type: self.raw.annotation_types,
        })
    }
}

impl From<RawEnumSchema> for EnumSchema {
    fn from(re: RawEnumSchema) -> EnumSchema {
        EnumSchema::new(re)
    }
}

impl ::core::cmp::PartialEq for EnumSchema {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl ::core::cmp::Eq for EnumSchema {}

impl ::core::hash::Hash for EnumSchema {
    fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl ::core::fmt::Debug for EnumSchema {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        match self.proto.get_display_name().map(|n| n.to_str()) {
            Ok(Ok(name)) => write!(f, "EnumSchema({name})"),
            _ => write!(f, "EnumSchema({:?})", self.raw),
        }
    }
}

/// An enumerant, with generics applied. (Generics may affect types of annotations.)
#[derive(Clone, Copy)]
pub struct Enumerant {
    ordinal: u16,
    parent: EnumSchema,
    proto: enumerant::Reader<'static>,
}

impl Enumerant {
    pub fn get_containing_enum(self) -> EnumSchema {
        self.parent
    }

    pub fn get_ordinal(self) -> u16 {
        self.ordinal
    }

    pub fn get_proto(self) -> enumerant::Reader<'static> {
        self.proto
    }

    pub fn get_annotations(self) -> Result<AnnotationList> {
        Ok(AnnotationList {
            annotations: self.proto.get_annotations()?,
            child_index: Some(self.ordinal),
            get_annotation_type: self.parent.raw.annotation_types,
        })
    }
}

impl ::core::cmp::PartialEq for Enumerant {
    fn eq(&self, other: &Self) -> bool {
        self.parent == other.parent && self.ordinal == other.ordinal
    }
}
impl ::core::cmp::Eq for Enumerant {}
impl ::core::hash::Hash for Enumerant {
    fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
        self.parent.hash(state);
        self.ordinal.hash(state);
    }
}

impl ::core::fmt::Debug for Enumerant {
    fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
        match self.proto.get_name().map(|n| n.to_str()) {
            Ok(Ok(name)) => write!(f, "Enumerant({name}, {:?})", self.parent),
            _ => write!(f, "Enumerant(ordinal {}, {:?})", self.ordinal, self.parent),
        }
    }
}

/// A list of enumerants.
#[derive(Clone, Copy)]
pub struct EnumerantList {
    enumerants: struct_list::Reader<'static, enumerant::Owned>,
    parent: EnumSchema,
}

impl EnumerantList {
    pub fn len(&self) -> u16 {
        self.enumerants.len().try_into().unwrap()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(self, ordinal: u16) -> Enumerant {
        Enumerant {
            proto: self.enumerants.get(ordinal as u32),
            ordinal,
            parent: self.parent,
        }
    }

    pub fn iter(self) -> ShortListIter<Self, Enumerant> {
        ShortListIter::new(self, self.len())
    }
}

impl IndexMove<u16, Enumerant> for EnumerantList {
    fn index_move(&self, index: u16) -> Enumerant {
        self.get(index)
    }
}

impl ::core::iter::IntoIterator for EnumerantList {
    type Item = Enumerant;
    type IntoIter = ShortListIter<Self, Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// An annotation.
#[derive(Clone, Copy)]
pub struct Annotation {
    proto: annotation::Reader<'static>,
    ty: introspect::Type,
}

impl Annotation {
    /// Gets the value held in this annotation.
    pub fn get_value(self) -> Result<dynamic_value::Reader<'static>> {
        dynamic_value::Reader::new(self.proto.get_value()?, self.ty)
    }

    /// Gets the ID of the annotation node.
    pub fn get_id(&self) -> u64 {
        self.proto.get_id()
    }

    /// Gets the type of the value held in this annotation.
    pub fn get_type(&self) -> introspect::Type {
        self.ty
    }
}

/// A list of annotations.
#[derive(Clone, Copy)]
pub struct AnnotationList {
    annotations: struct_list::Reader<'static, annotation::Owned>,
    child_index: Option<u16>,
    get_annotation_type: fn(Option<u16>, u32) -> introspect::Type,
}

pub const EMPTY_ARENA: crate::private::arena::GeneratedCodeArena =
    crate::private::arena::GeneratedCodeArena::new(&[]);

impl AnnotationList {
    pub fn len(&self) -> u32 {
        self.annotations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(self, index: u32) -> Annotation {
        let proto = self.annotations.get(index);
        #[allow(unpredictable_function_pointer_comparisons)]
        let ty = if self.get_annotation_type != dynamic_annotation_marker {
            (self.get_annotation_type)(self.child_index, index)
        } else {
            match proto.get_value().unwrap().which().unwrap() {
                crate::schema_capnp::value::Which::Void(_) => TypeVariant::Void,
                crate::schema_capnp::value::Which::Bool(_) => TypeVariant::Bool,
                crate::schema_capnp::value::Which::Int8(_) => TypeVariant::Int8,
                crate::schema_capnp::value::Which::Int16(_) => TypeVariant::Int16,
                crate::schema_capnp::value::Which::Int32(_) => TypeVariant::Int32,
                crate::schema_capnp::value::Which::Int64(_) => TypeVariant::Int64,
                crate::schema_capnp::value::Which::Uint8(_) => TypeVariant::UInt8,
                crate::schema_capnp::value::Which::Uint16(_) => TypeVariant::UInt16,
                crate::schema_capnp::value::Which::Uint32(_) => TypeVariant::UInt32,
                crate::schema_capnp::value::Which::Uint64(_) => TypeVariant::UInt64,
                crate::schema_capnp::value::Which::Float32(_) => TypeVariant::Float32,
                crate::schema_capnp::value::Which::Float64(_) => TypeVariant::Float64,
                crate::schema_capnp::value::Which::Text(_) => TypeVariant::Text,
                crate::schema_capnp::value::Which::Data(_) => TypeVariant::Data,
                crate::schema_capnp::value::Which::List(_) => {
                    todo!();
                }
                crate::schema_capnp::value::Which::Enum(_) => TypeVariant::Enum(RawEnumSchema {
                    arena: &EMPTY_ARENA,
                    annotation_types: dynamic_annotation_marker,
                }),
                crate::schema_capnp::value::Which::Struct(_) => todo!(),
                crate::schema_capnp::value::Which::Interface(_) => {
                    TypeVariant::Capability(RawCapabilitySchema::new(&EMPTY_ARENA))
                }
                crate::schema_capnp::value::Which::AnyPointer(_) => TypeVariant::AnyPointer,
            }
            .into()
        };

        Annotation { proto, ty }
    }

    /// Returns the first annotation in the list that matches `id`.
    /// Otherwise returns `None`.
    pub fn find(self, id: u64) -> Option<Annotation> {
        self.iter().find(|&annotation| annotation.get_id() == id)
    }

    pub fn iter(self) -> ListIter<Self, Annotation> {
        ListIter::new(self, self.len())
    }
}

impl IndexMove<u32, Annotation> for AnnotationList {
    fn index_move(&self, index: u32) -> Annotation {
        self.get(index)
    }
}

impl ::core::iter::IntoIterator for AnnotationList {
    type Item = Annotation;
    type IntoIter = ListIter<Self, Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A method
#[derive(Clone, Copy)]
pub struct Method {
    pub proto: crate::schema_capnp::method::Reader<'static>,
    pub ordinal: u16,
    pub parent: CapabilitySchema,
    pub params: introspect::Type,
    pub results: introspect::Type,
}

/// A list of methods of an interface.
#[derive(Clone, Copy)]
pub struct MethodList {
    pub(crate) methods: crate::struct_list::Reader<'static, crate::schema_capnp::method::Owned>,
    pub(crate) parent: CapabilitySchema,
}

impl MethodList {
    pub fn len(&self) -> u16 {
        self.methods.len().try_into().unwrap()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[allow(unpredictable_function_pointer_comparisons)]
    pub fn get(self, ordinal: u16) -> Method {
        let proto = self.methods.get(ordinal as u32);
        Method {
            proto,
            ordinal,
            parent: self.parent,
            params: if self.parent._raw.params_types != dynamic_struct_marker {
                (self.parent._raw.params_types)(ordinal)
            } else {
                #[cfg(not(all(feature = "std", feature = "alloc")))]
                panic!("Dynamic lookup requires alloc");

                #[cfg(all(feature = "std", feature = "alloc"))]
                get_type_variant(
                    &self
                        .parent
                        ._raw
                        .token
                        .expect("Dynamic schema doesn't have a token!"),
                    proto.get_param_struct_type(),
                )
                .unwrap()
                .into()
            },
            results: if self.parent._raw.result_types != dynamic_struct_marker {
                (self.parent._raw.result_types)(ordinal)
            } else {
                #[cfg(not(all(feature = "std", feature = "alloc")))]
                panic!("Dynamic lookup requires alloc");

                #[cfg(all(feature = "std", feature = "alloc"))]
                get_type_variant(
                    &self
                        .parent
                        ._raw
                        .token
                        .expect("Dynamic schema doesn't have a token!"),
                    proto.get_result_struct_type(),
                )
                .unwrap()
                .into()
            },
        }
    }

    pub fn iter(self) -> ShortListIter<Self, Method> {
        ShortListIter::new(self, self.len())
    }
}

impl IndexMove<u16, Method> for MethodList {
    fn index_move(&self, index: u16) -> Method {
        self.get(index)
    }
}

impl ::core::iter::IntoIterator for MethodList {
    type Item = Method;
    type IntoIter = ShortListIter<Self, Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A capability schema
#[derive(Clone, Copy)]
pub struct CapabilitySchema {
    pub(crate) _raw: RawCapabilitySchema,
    pub(crate) proto: node::Reader<'static>,
}

impl CapabilitySchema {
    pub fn new(raw: RawCapabilitySchema) -> Self {
        let proto = crate::any_pointer::Reader::new(
            layout::PointerReader::get_root_from_arena(raw.arena).unwrap(),
        )
        .get_as()
        .unwrap();
        Self { _raw: raw, proto }
    }

    pub fn get_proto(self) -> node::Reader<'static> {
        self.proto
    }

    pub fn get_methods(self) -> Result<MethodList> {
        if let node::Interface(s) = self.proto.which()? {
            Ok(MethodList {
                methods: s.get_methods()?,
                parent: self,
            })
        } else {
            unreachable!("A CapabilitySchema was created on a node that wasn't an interface???");
        }
    }
}

impl From<RawCapabilitySchema> for CapabilitySchema {
    fn from(re: RawCapabilitySchema) -> CapabilitySchema {
        CapabilitySchema::new(re)
    }
}

#[cfg(test)]
mod tests {
    use crate::introspect::Introspect;

    #[cfg(feature = "std")]
    #[test]
    fn fields_can_be_hashed() {
        let crate::introspect::TypeVariant::Struct(struct_schema) =
            crate::schema_capnp::node::Owned::introspect().which()
        else {
            panic!("Expected a struct schema");
        };

        let struct_schema = crate::schema::StructSchema::new(struct_schema);

        let display_name = struct_schema.get_field_by_name("displayName").unwrap();
        let id = struct_schema.get_field_by_name("id").unwrap();

        let mut map = std::collections::HashMap::new();
        map.insert(display_name, 1);
        map.insert(id, 2);

        assert_eq!(map.get(&display_name), Some(&1));
        assert_eq!(map.get(&id), Some(&2));
        assert_eq!(
            map.get(&struct_schema.get_field_by_name("displayName").unwrap()),
            Some(&1)
        );
        assert_eq!(
            map.get(&struct_schema.get_field_by_name("id").unwrap()),
            Some(&2)
        );
    }

    #[test]
    fn fields_can_be_compared() {
        let crate::introspect::TypeVariant::Struct(struct_schema) =
            crate::schema_capnp::node::Owned::introspect().which()
        else {
            panic!("Expected a struct schema");
        };

        let struct_schema = crate::schema::StructSchema::new(struct_schema);

        let display_name = struct_schema.get_field_by_name("displayName").unwrap();
        let id = struct_schema.get_field_by_name("id").unwrap();

        assert_eq!(display_name, display_name);
        assert_eq!(
            display_name,
            struct_schema.get_field_by_name("displayName").unwrap()
        );
        assert_eq!(id, id);
        assert_eq!(id, struct_schema.get_field_by_name("id").unwrap());

        assert_ne!(display_name, id);
    }

    #[cfg(feature = "std")]
    #[test]
    fn schemas_can_be_hashed() {
        let node_schema = {
            let crate::introspect::TypeVariant::Struct(schema) =
                crate::schema_capnp::node::Owned::introspect().which()
            else {
                panic!("Expected a struct schema");
            };

            crate::schema::StructSchema::new(schema)
        };
        let cgr_schema = {
            let crate::introspect::TypeVariant::Struct(schema) =
                crate::schema_capnp::code_generator_request::Owned::introspect().which()
            else {
                panic!("Expected a struct schema");
            };
            crate::schema::StructSchema::new(schema)
        };

        let mut map = std::collections::HashMap::new();
        map.insert(node_schema, 1);
        map.insert(cgr_schema, 2);

        assert_eq!(map.get(&node_schema), Some(&1));
        assert_eq!(map.get(&cgr_schema), Some(&2));
    }

    #[test]
    fn schemas_can_be_compared() {
        let node_schema = {
            let crate::introspect::TypeVariant::Struct(schema) =
                crate::schema_capnp::node::Owned::introspect().which()
            else {
                panic!("Expected a struct schema");
            };

            crate::schema::StructSchema::new(schema)
        };
        let cgr_schema = {
            let crate::introspect::TypeVariant::Struct(schema) =
                crate::schema_capnp::code_generator_request::Owned::introspect().which()
            else {
                panic!("Expected a struct schema");
            };
            crate::schema::StructSchema::new(schema)
        };

        assert_eq!(node_schema, node_schema);
        assert_eq!(cgr_schema, cgr_schema);
        assert_ne!(node_schema, cgr_schema);
    }

    #[test]
    fn enum_schemas_can_be_compared() {
        let crate::introspect::TypeVariant::Enum(raw) =
            crate::schema_capnp::ElementSize::introspect().which()
        else {
            panic!("Expected an enum schema");
        };
        let schema = crate::schema::EnumSchema::new(raw);

        assert_eq!(schema, crate::schema::EnumSchema::new(raw));

        let enumerants = schema.get_enumerants().unwrap();
        assert_eq!(enumerants.get(0), enumerants.get(0));
        assert_ne!(enumerants.get(0), enumerants.get(1));
    }

    #[cfg(feature = "std")]
    #[test]
    fn enumerants_can_be_hashed() {
        let crate::introspect::TypeVariant::Enum(raw) =
            crate::schema_capnp::ElementSize::introspect().which()
        else {
            panic!("Expected an enum schema");
        };
        let schema = crate::schema::EnumSchema::new(raw);
        let enumerants = schema.get_enumerants().unwrap();

        let mut map = std::collections::HashMap::new();
        map.insert(enumerants.get(0), 0);
        map.insert(enumerants.get(1), 1);

        assert_eq!(map.get(&enumerants.get(0)), Some(&0));
        assert_eq!(map.get(&enumerants.get(1)), Some(&1));
    }

    #[test]
    fn type_variants_can_be_compared() {
        use crate::introspect::TypeVariant;

        assert_eq!(u32::introspect().which(), TypeVariant::UInt32);
        assert_ne!(u32::introspect().which(), TypeVariant::Int32);
        assert_eq!(
            crate::schema_capnp::node::Owned::introspect().which(),
            crate::schema_capnp::node::Owned::introspect().which()
        );
        assert_ne!(
            crate::schema_capnp::node::Owned::introspect().which(),
            crate::schema_capnp::code_generator_request::Owned::introspect().which()
        );
    }
}
