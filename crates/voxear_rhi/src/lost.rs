//! What the engine can say when the GPU stops: a device lost names the pass
//! each queue last reached and the buffer a shader read or wrote out of
//! bounds, so a crash's log points at its cause.
//!
//! Each render-graph pass leaves a checkpoint as it starts
//! (`VK_NV_device_diagnostic_checkpoints`, where the driver has it), and the
//! driver says which ones the GPU reached. Where the driver reports faults
//! (`VK_EXT_device_fault`), the address that faulted is matched against
//! every buffer's addresses. `VOXEAR_GPU_CHECKPOINTS=0` leaves the
//! checkpoints off.

use std::{
    collections::{BTreeMap, HashMap},
    ffi::{CStr, c_void},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use ash::{ext, nv, vk};

use crate::Gpu;

/// The driver's tools for a lost device, where it has them, and what they
/// are matched against.
#[derive(Default)]
pub(crate) struct LostDevice {
    pub(crate) fault: Option<ext::device_fault::Device>,
    pub(crate) checkpoints: Option<nv::device_diagnostic_checkpoints::Device>,
    /// The names checkpoints carry, by their number less one.
    names: Mutex<Names>,
    /// Every buffer's first address, with its size and name.
    buffers: Mutex<BTreeMap<u64, (u64, String)>>,
    /// Said once: every call after the device is lost fails the same way.
    reported: AtomicBool,
}

#[derive(Default)]
struct Names {
    numbers: HashMap<String, usize>,
    names: Vec<String>,
}

impl LostDevice {
    pub(crate) fn new(
        fault: Option<ext::device_fault::Device>,
        checkpoints: Option<nv::device_diagnostic_checkpoints::Device>,
    ) -> Self {
        Self { fault, checkpoints, ..Self::default() }
    }

    /// The number a checkpoint carries for `name`, the same each time.
    fn marker(&self, name: &str) -> usize {
        let mut names = self.names.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(&number) = names.numbers.get(name) {
            return number;
        }
        names.names.push(name.to_string());
        let number = names.names.len();
        names.numbers.insert(name.to_string(), number);
        number
    }

    fn name(&self, marker: usize) -> String {
        let names = self.names.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        marker.checked_sub(1).and_then(|at| names.names.get(at).cloned()).unwrap_or_else(|| "nothing".into())
    }

    pub(crate) fn add_buffer(&self, address: u64, size: u64, name: &str) {
        if address != 0 {
            self.buffers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(address, (size, name.into()));
        }
    }

    pub(crate) fn remove_buffer(&self, address: u64) {
        self.buffers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&address);
    }

    /// The buffer `address` is in, or the nearest below it and how far past
    /// its end it is.
    fn buffer_at(&self, address: u64) -> String {
        let buffers = self.buffers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match buffers.range(..=address).next_back() {
            Some((&start, (size, name))) if address < start + size => {
                format!("in {name} ({size} bytes), {} bytes in", address - start)
            }
            Some((&start, (size, name))) => {
                format!("{} bytes past the end of {name} ({size} bytes)", address - start - size)
            }
            None => "below every buffer".into(),
        }
    }
}

/// Whether to leave checkpoints in command buffers, where the driver can.
pub(crate) fn wants_checkpoints() -> bool {
    crate::wanted("VOXEAR_GPU_CHECKPOINTS", true)
}

impl Gpu {
    /// Leaves a checkpoint named `name` in `cmd`, for a lost device's report
    /// to say whether the GPU reached it.
    pub fn checkpoint(&self, cmd: vk::CommandBuffer, name: &str) {
        let Some(checkpoints) = &self.lost.checkpoints else { return };
        let marker = self.lost.marker(name);
        unsafe { checkpoints.cmd_set_checkpoint(cmd, marker as *const c_void) };
    }

    /// Passes `result` on; when it says the device was lost, first logs,
    /// once, what the driver can say of why.
    pub fn check<T>(&self, result: Result<T, vk::Result>) -> Result<T, vk::Result> {
        if result.as_ref().err() == Some(&vk::Result::ERROR_DEVICE_LOST)
            && !self.lost.reported.swap(true, Ordering::Relaxed)
        {
            tracing::error!("the GPU stopped (device lost): {}", self.lost_report());
        }
        result
    }

    /// What the driver says of a lost device: each queue's last checkpoints
    /// and the faults it saw, with the buffers they were in.
    pub fn lost_report(&self) -> String {
        let mut parts = Vec::new();
        let queues = std::iter::once(("frames", self.queue)).chain(self.beside_queue.map(|q| ("beside", q)));
        if let Some(checkpoints) = &self.lost.checkpoints {
            for (queue_name, queue) in queues {
                parts.push(format!("{queue_name} queue: {}", self.reached(checkpoints, queue)));
            }
        } else {
            parts.push("no checkpoints (the driver has none, or VOXEAR_GPU_CHECKPOINTS=0)".into());
        }
        match &self.lost.fault {
            Some(fault) => parts.extend(self.faults(fault)),
            None => parts.push("the driver does not report faults".into()),
        }
        parts.join("; ")
    }

    /// The last checkpoint the queue's commands started and the last they
    /// finished.
    fn reached(&self, checkpoints: &nv::device_diagnostic_checkpoints::Device, queue: vk::Queue) -> String {
        let count = unsafe { checkpoints.get_queue_checkpoint_data_len(queue) };
        let mut data = vec![vk::CheckpointDataNV::default(); count];
        unsafe { checkpoints.get_queue_checkpoint_data(queue, &mut data) };
        if data.is_empty() {
            return "no checkpoint reached".into();
        }
        let named = |stage: vk::PipelineStageFlags| {
            data.iter()
                .filter(|d| d.stage.contains(stage))
                .map(|d| self.lost.name(d.p_checkpoint_marker as usize))
                .last()
        };
        let started = named(vk::PipelineStageFlags::TOP_OF_PIPE).unwrap_or_else(|| "nothing".into());
        let finished = named(vk::PipelineStageFlags::BOTTOM_OF_PIPE).unwrap_or_else(|| "nothing".into());
        format!("last pass started {started}, last finished {finished}")
    }

    /// The faults the driver saw: what each was, at which address, and the
    /// buffer that address is in.
    fn faults(&self, fault: &ext::device_fault::Device) -> Vec<String> {
        let get = fault.fp().get_device_fault_info_ext;
        let mut counts = vk::DeviceFaultCountsEXT::default();
        if unsafe { get(self.device.handle(), &mut counts, std::ptr::null_mut()) } != vk::Result::SUCCESS {
            return vec!["the driver would not say what faulted".into()];
        }
        let mut addresses = vec![vk::DeviceFaultAddressInfoEXT::default(); counts.address_info_count as usize];
        let mut vendors = vec![vk::DeviceFaultVendorInfoEXT::default(); counts.vendor_info_count as usize];
        counts.vendor_binary_size = 0;
        let mut info = vk::DeviceFaultInfoEXT {
            p_address_infos: addresses.as_mut_ptr(),
            p_vendor_infos: vendors.as_mut_ptr(),
            ..Default::default()
        };
        let got = unsafe { get(self.device.handle(), &mut counts, &mut info) };
        if got != vk::Result::SUCCESS && got != vk::Result::INCOMPLETE {
            return vec!["the driver would not say what faulted".into()];
        }
        let text = |chars: &[std::ffi::c_char]| {
            let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let mut found = vec![format!("fault: {}", text(&info.description))];
        addresses.truncate(counts.address_info_count as usize);
        for address in &addresses {
            let precision = address.address_precision.max(1);
            let at = address.reported_address & !(precision - 1);
            found.push(format!(
                "{} at {:#x} (to {precision} bytes), {}",
                kind(address.address_type),
                address.reported_address,
                self.lost.buffer_at(at)
            ));
        }
        for vendor in vendors.iter().take(counts.vendor_info_count as usize) {
            found.push(format!(
                "driver: {} (code {:#x}, data {:#x})",
                text(&vendor.description),
                vendor.vendor_fault_code,
                vendor.vendor_fault_data
            ));
        }
        found
    }
}

/// What a faulting address was used for, in words.
fn kind(kind: vk::DeviceFaultAddressTypeEXT) -> &'static str {
    match kind {
        vk::DeviceFaultAddressTypeEXT::READ_INVALID => "a read",
        vk::DeviceFaultAddressTypeEXT::WRITE_INVALID => "a write",
        vk::DeviceFaultAddressTypeEXT::EXECUTE_INVALID => "running code",
        vk::DeviceFaultAddressTypeEXT::INSTRUCTION_POINTER_UNKNOWN => "an instruction",
        vk::DeviceFaultAddressTypeEXT::INSTRUCTION_POINTER_INVALID => "an instruction",
        vk::DeviceFaultAddressTypeEXT::INSTRUCTION_POINTER_FAULT => "an instruction",
        _ => "an access",
    }
}

/// Whether the device has extension `name`.
pub(crate) fn has_extension(instance: &ash::Instance, physical: vk::PhysicalDevice, name: &CStr) -> bool {
    let extensions = unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    extensions.iter().any(|e| e.extension_name_as_c_str() == Ok(name))
}

/// Whether the device can report faults, the extension and its feature.
pub(crate) fn reports_faults(instance: &ash::Instance, physical: vk::PhysicalDevice) -> bool {
    if !has_extension(instance, physical, ext::device_fault::NAME) {
        return false;
    }
    let mut fault = vk::PhysicalDeviceFaultFeaturesEXT::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut fault);
    unsafe { instance.get_physical_device_features2(physical, &mut features) };
    fault.device_fault == vk::TRUE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_faulting_address_names_its_buffer() {
        let lost = LostDevice::default();
        lost.add_buffer(0x1000, 0x100, "Voxel Bricks");
        lost.add_buffer(0x2000, 0x40, "Ghost Cells");
        assert_eq!(lost.buffer_at(0x1010), "in Voxel Bricks (256 bytes), 16 bytes in");
        assert_eq!(lost.buffer_at(0x2048), "8 bytes past the end of Ghost Cells (64 bytes)");
        assert_eq!(lost.buffer_at(0x10), "below every buffer");
        lost.remove_buffer(0x2000);
        assert_eq!(lost.buffer_at(0x2048), "3912 bytes past the end of Voxel Bricks (256 bytes)");
    }

    #[test]
    fn a_checkpoint_keeps_its_number() {
        let lost = LostDevice::default();
        let shadows = lost.marker("Shadows");
        assert_eq!(lost.marker("Sky"), shadows + 1);
        assert_eq!(lost.marker("Shadows"), shadows);
        assert_eq!(lost.name(shadows), "Shadows");
        assert_eq!(lost.name(0), "nothing");
    }
}
