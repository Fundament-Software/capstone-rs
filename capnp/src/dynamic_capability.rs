//! Dynamically-typed capabilities.
use crate::{Result, dynamic_value, private::layout, schema::CapabilitySchema};

/// A dynamic capability, which delays ClientHook resolution to conform to Reader trait expectations
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    schema: CapabilitySchema,
    reader: layout::PointerReader<'a>,
}

impl<'a> From<Reader<'a>> for dynamic_value::Reader<'a> {
    fn from(x: Reader<'a>) -> dynamic_value::Reader<'a> {
        dynamic_value::Reader::Capability(x)
    }
}

impl<'a> Reader<'a> {
    pub fn new(reader: layout::PointerReader<'a>, schema: CapabilitySchema) -> Self {
        Self { reader, schema }
    }

    pub fn total_size(&self) -> Result<crate::MessageSize> {
        self.reader.total_size()
    }

    pub fn get_schema(&self) -> CapabilitySchema {
        self.schema
    }

    #[cfg(feature = "alloc")]
    pub fn get_client_hook(
        &self,
    ) -> Result<alloc::boxed::Box<dyn crate::private::capability::ClientHook>> {
        self.reader.get_capability()
    }
}

/// A dynamic capability, which delays ClientHook resolution to conform to Builder trait expectations
pub struct Builder<'a> {
    schema: CapabilitySchema,
    builder: layout::PointerBuilder<'a>,
}

impl<'a> Builder<'a> {
    pub fn new(builder: layout::PointerBuilder<'a>, schema: CapabilitySchema) -> Self {
        Self { builder, schema }
    }

    pub fn reborrow(&mut self) -> Builder<'_> {
        Builder {
            builder: self.builder.reborrow(),
            schema: self.schema,
        }
    }

    pub fn reborrow_as_reader(&self) -> Reader<'_> {
        Reader {
            reader: self.builder.as_reader(),
            schema: self.schema,
        }
    }

    pub fn into_reader(self) -> Reader<'a> {
        Reader {
            schema: self.schema,
            reader: self.builder.into_reader(),
        }
    }

    pub fn get_schema(&self) -> CapabilitySchema {
        self.schema
    }

    #[cfg(feature = "alloc")]
    pub fn get_client_hook(
        &self,
    ) -> Result<alloc::boxed::Box<dyn crate::private::capability::ClientHook>> {
        self.builder.get_capability()
    }

    #[cfg(feature = "alloc")]
    pub fn set(&mut self, hook: alloc::boxed::Box<dyn crate::private::capability::ClientHook>) {
        self.builder.set_capability(hook)
    }
}

#[cfg(feature = "alloc")]
impl<'a> crate::traits::SetterInput<crate::any_pointer::Owned> for Reader<'a> {
    fn set_pointer_builder<'b>(
        mut pointer: crate::private::layout::PointerBuilder<'b>,
        value: Reader<'a>,
        _: bool,
    ) -> Result<()> {
        pointer.set_capability(value.get_client_hook()?);
        Ok(())
    }
}

impl core::fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&crate::dynamic_value::Reader::from(*self), f)
    }
}
