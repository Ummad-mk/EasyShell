//! Windows MediaFoundation Camera device enumeration & Quick Camera Mirror launch helper.
//! Uses `MFCreateAttributes` + `MFEnumDeviceSources(MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)`
//! cleanly off the UI thread so listing webcams never activates a camera stream or triggers privacy LEDs.

use std::ptr::null_mut;

use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, MF_API_VERSION, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID, MFCreateAttributes,
    MFEnumDeviceSources, MFShutdown, MFStartup, MFSTARTUP_LITE,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CameraSummary {
    pub devices: Vec<String>,
    pub in_use_by: Vec<String>,
}

/// Lists attached webcam devices passively (without opening video streams or turning on camera LEDs).
pub fn query_cameras() -> CameraSummary {
    let mut devices = Vec::new();
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mf_ok = MFStartup(MF_API_VERSION, MFSTARTUP_LITE).is_ok();
        if mf_ok {
            let mut attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut attrs, 1).is_ok()
                && let Some(attr) = attrs
                && attr.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID).is_ok()
            {
                let mut pp_devices: *mut Option<IMFActivate> = null_mut();
                let mut count = 0u32;
                if MFEnumDeviceSources(&attr, &mut pp_devices, &mut count).is_ok() && !pp_devices.is_null() {
                    let slice = std::slice::from_raw_parts_mut(pp_devices, count as usize);
                    for act_opt in slice {
                        if let Some(act) = act_opt.take() {
                            let mut pwstr = windows::core::PWSTR::null();
                            let mut cch = 0u32;
                            if act.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut pwstr, &mut cch).is_ok()
                                && !pwstr.is_null()
                            {
                                let s = pwstr.to_string().unwrap_or_default();
                                if !s.trim().is_empty() {
                                    devices.push(s);
                                }
                                CoTaskMemFree(Some(pwstr.0 as *const _));
                            }
                        }
                    }
                    CoTaskMemFree(Some(pp_devices as *const _));
                }
            }
            let _ = MFShutdown();
        }
        if com_ok {
            CoUninitialize();
        }
    }
    let in_use_by = super::inuse::read().camera;
    CameraSummary { devices, in_use_by }
}

/// Opens Windows Camera app cleanly for a quick pre-meeting mirror check.
pub fn open_camera_mirror() {
    let _ = std::process::Command::new("explorer.exe").arg("microsoft.windows.camera:").spawn();
}

#[cfg(test)]
mod tests {
    use super::query_cameras;

    #[test]
    fn passive_camera_query_never_panics() {
        let summary = query_cameras();
        let _ = (summary.devices.len(), summary.in_use_by.len());
    }
}
