use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::module::BytecodeModule;
use crate::runtime::automation::{AutomationHost, default_automation_host};
use crate::runtime::callback::CallbackState;
use crate::runtime::error_state::ErrorState;
use crate::runtime::file_system::FileSystemState;
use crate::runtime::object::ObjectRef;
use crate::runtime::pointer::PointerState;
use crate::runtime::record::default_cell_for_decl;
use crate::runtime::reference_cell::ReferenceCell;
use crate::vm::frame::CallFrame;
use crate::vm::{VmError, VmResult};

pub struct ThreadContext<'a> {
    pub module: &'a BytecodeModule,
    pub frames: Vec<CallFrame>,
    pub output: Vec<String>,
    pub err_state: ErrorState,
    pub files: FileSystemState,
    pub automation_host: Rc<dyn AutomationHost>,
    pub module_globals: Vec<ReferenceCell>,
    pub static_locals: Vec<Vec<ReferenceCell>>,
    pub class_objects: HashMap<String, ObjectRef>,
    pub subscriptions: Vec<EventSubscription>,
    pub pointer_state: PointerState,
    pub callback_state: CallbackState,
}

#[derive(Debug, Clone)]
pub struct EventSubscription {
    pub source_id: usize,
    pub event_name: String,
    pub listener: EventListenerTarget,
    pub handler_index: usize,
    pub slot_name: String,
}

#[derive(Debug, Clone)]
pub enum EventListenerTarget {
    Module,
    Object(ObjectRef),
}

impl<'a> ThreadContext<'a> {
    #[allow(dead_code)]
    pub fn new(module: &'a BytecodeModule) -> Self {
        Self::new_with_host(module, default_automation_host())
    }

    pub fn new_with_host(
        module: &'a BytecodeModule,
        automation_host: Rc<dyn AutomationHost>,
    ) -> Self {
        let module_globals = module
            .module_slots
            .iter()
            .map(|slot| {
                default_cell_for_decl(
                    module,
                    slot.symbol.ty,
                    slot.symbol.array_element_type,
                    slot.symbol.object_class.as_deref(),
                    slot.symbol.fixed_string_len,
                )
            })
            .collect();
        let static_locals = module
            .procedures
            .iter()
            .map(|procedure| {
                procedure
                    .static_slots
                    .iter()
                    .map(|slot| {
                        default_cell_for_decl(
                            module,
                            slot.symbol.ty(),
                            slot.symbol.array_element_type(),
                            slot.symbol.object_class(),
                            slot.symbol.fixed_string_len(),
                        )
                    })
                    .collect()
            })
            .collect();
        Self {
            module,
            frames: Vec::new(),
            output: Vec::new(),
            err_state: ErrorState::default(),
            files: FileSystemState::default(),
            automation_host,
            module_globals,
            static_locals,
            class_objects: HashMap::new(),
            subscriptions: Vec::new(),
            pointer_state: PointerState::default(),
            callback_state: CallbackState::default(),
        }
    }

    pub fn current_frame(&self) -> VmResult<&CallFrame> {
        self.frames
            .last()
            .ok_or_else(|| VmError::runtime("no active frame"))
    }

    pub fn current_frame_mut(&mut self) -> VmResult<&mut CallFrame> {
        self.frames
            .last_mut()
            .ok_or_else(|| VmError::runtime("no active frame"))
    }

    pub fn load_global(&self, index: usize) -> VmResult<ReferenceCell> {
        self.module_globals
            .get(index)
            .cloned()
            .ok_or_else(|| VmError::runtime(format!("module slot {index} out of range")))
    }

    pub fn load_static(&self, procedure_index: usize, index: usize) -> VmResult<ReferenceCell> {
        self.static_locals
            .get(procedure_index)
            .and_then(|slots| slots.get(index))
            .cloned()
            .ok_or_else(|| {
                VmError::runtime(format!(
                    "static slot {index} out of range for procedure {procedure_index}"
                ))
            })
    }

    pub fn load_class_object(&self, class_name: &str) -> Option<ObjectRef> {
        self.class_objects
            .get(&crate::semantic::scope::normalize_name(class_name))
            .cloned()
    }

    pub fn store_class_object(&mut self, class_name: &str, object: ObjectRef) {
        self.class_objects
            .insert(crate::semantic::scope::normalize_name(class_name), object);
    }

    pub fn update_module_with_events(
        &mut self,
        slot_index: usize,
        value: &crate::runtime::value::Value,
    ) -> VmResult<()> {
        let slot =
            self.module.module_slots.get(slot_index).ok_or_else(|| {
                VmError::runtime(format!("module slot {slot_index} out of range"))
            })?;
        self.replace_subscription(
            EventListenerTarget::Module,
            &slot.symbol.name,
            slot.symbol.object_class.as_deref(),
            value,
        )
    }

    pub fn update_field_with_events(
        &mut self,
        owner: &ObjectRef,
        field_index: usize,
        value: &crate::runtime::value::Value,
    ) -> VmResult<()> {
        let class_name = owner.borrow().class_name.clone();
        let class = self
            .module
            .classes
            .iter()
            .find(|class| class.name.eq_ignore_ascii_case(&class_name))
            .ok_or_else(|| VmError::runtime(format!("class `{class_name}` not found")))?;
        let field = class
            .fields
            .get(field_index)
            .ok_or_else(|| VmError::runtime(format!("field index {field_index} out of range")))?;
        self.replace_subscription(
            EventListenerTarget::Object(owner.clone()),
            &field.name,
            field.object_class.as_deref(),
            value,
        )
    }

    pub fn subscriptions_for_event(
        &self,
        source: &ObjectRef,
        event_name: &str,
    ) -> Vec<EventSubscription> {
        let source_id = object_id(source);
        self.subscriptions
            .iter()
            .filter(|subscription| {
                subscription.source_id == source_id
                    && subscription.event_name.eq_ignore_ascii_case(event_name)
            })
            .cloned()
            .collect()
    }

    fn replace_subscription(
        &mut self,
        listener: EventListenerTarget,
        slot_name: &str,
        source_class: Option<&str>,
        value: &crate::runtime::value::Value,
    ) -> VmResult<()> {
        self.subscriptions.retain(|subscription| {
            !(subscription.slot_name.eq_ignore_ascii_case(slot_name)
                && listener_matches(&subscription.listener, &listener))
        });

        let crate::runtime::value::Value::Object(Some(source)) = value else {
            return Ok(());
        };
        let source_class = source_class
            .map(str::to_string)
            .unwrap_or_else(|| source.borrow().class_name.clone());
        if source.borrow().is_com_backed() {
            let adapter = source.borrow().com()?.adapter.clone();
            for event_name in adapter.supported_events() {
                let handler_name = format!("{}_{}", slot_name, event_name);
                if let Some(handler_index) =
                    find_handler_index(self.module, &listener, &handler_name)
                {
                    self.subscriptions.push(EventSubscription {
                        source_id: object_id(source),
                        event_name,
                        listener: listener.clone(),
                        handler_index,
                        slot_name: slot_name.to_string(),
                    });
                }
            }
            return Ok(());
        }
        let class = self
            .module
            .classes
            .iter()
            .find(|class| class.name.eq_ignore_ascii_case(&source_class))
            .ok_or_else(|| VmError::runtime(format!("class `{source_class}` not found")))?;

        for event in &class.events {
            let handler_name = format!("{}_{}", slot_name, event.name);
            if let Some(handler_index) = find_handler_index(self.module, &listener, &handler_name) {
                self.subscriptions.push(EventSubscription {
                    source_id: object_id(source),
                    event_name: event.name.clone(),
                    listener: listener.clone(),
                    handler_index,
                    slot_name: slot_name.to_string(),
                });
            }
        }
        Ok(())
    }
}

pub(crate) fn object_id(object: &ObjectRef) -> usize {
    if let Ok(borrowed) = object.try_borrow() {
        if let Ok(com) = borrowed.com() {
            if let Some(pointer) = com.adapter.native_interface_pointer() {
                return pointer;
            }
        }
    }
    Rc::as_ptr(object) as usize
}

fn listener_matches(left: &EventListenerTarget, right: &EventListenerTarget) -> bool {
    match (left, right) {
        (EventListenerTarget::Module, EventListenerTarget::Module) => true,
        (EventListenerTarget::Object(left), EventListenerTarget::Object(right)) => {
            Rc::ptr_eq(left, right)
        }
        _ => false,
    }
}

fn find_handler_index(
    module: &BytecodeModule,
    listener: &EventListenerTarget,
    handler_name: &str,
) -> Option<usize> {
    module
        .procedures
        .iter()
        .position(|procedure| match listener {
            EventListenerTarget::Module => {
                procedure.symbol.owner_class.is_none()
                    && procedure.symbol.name.eq_ignore_ascii_case(handler_name)
            }
            EventListenerTarget::Object(object) => {
                procedure
                    .symbol
                    .owner_class
                    .as_deref()
                    .is_some_and(|owner| owner.eq_ignore_ascii_case(&object.borrow().class_name))
                    && procedure.symbol.name.eq_ignore_ascii_case(handler_name)
            }
        })
}
