//! Output devices, volumes and the microphone, through Core Audio.

// COM method names come from the interface definition.
#![allow(non_snake_case)]

use super::apps::{Names, path_of};
use super::{AppVolume, Audio, Microphone, Output};
use std::ffi::c_void;
use windows::Win32::Devices::FunctionDiscovery::{PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Result, interface};

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn default_device(flow: EDataFlow) -> Result<IMMDevice> {
    unsafe { enumerator()?.GetDefaultAudioEndpoint(flow, eConsole) }
}

fn endpoint_volume(flow: EDataFlow) -> Result<IAudioEndpointVolume> {
    unsafe { default_device(flow)?.Activate(CLSCTX_ALL, None) }
}

fn id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let raw = device.GetId()?;
        let id = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        Ok(id)
    }
}

fn text(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    let value = unsafe { device.OpenPropertyStore(STGM_READ).ok()?.GetValue(key).ok()? };
    Some(value.to_string()).filter(|s| !s.is_empty())
}

pub fn read(names: &mut Names) -> Option<Audio> {
    let device = default_device(eRender).ok()?;
    let volume = unsafe { endpoint_volume(eRender).ok()?.GetMasterVolumeLevelScalar().ok()? };
    Some(Audio {
        outputs: outputs(&id(&device).ok()?).unwrap_or_default(),
        volume: percent(volume),
        apps: apps(&device, names),
        microphone: microphone(names),
    })
}

fn outputs(active: &str) -> Result<Vec<Output>> {
    let mut found = Vec::new();
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let id = id(&device)?;
            let full = text(&device, &PKEY_Device_FriendlyName).unwrap_or_default();
            let short = text(&device, &PKEY_DeviceInterface_FriendlyName).unwrap_or_else(|| full.clone());
            found.push((id, short, full));
        }
    }
    let ambiguous = |short: &str| found.iter().filter(|(_, s, _)| s == short).count() > 1;
    Ok(found
        .iter()
        .map(|(id, short, full)| Output {
            id: id.clone(),
            name: if ambiguous(short) { full.clone() } else { short.clone() },
            active: id == active,
        })
        .collect())
}

/// Sessions of a device that are still alive, with the program path they belong to.
fn sessions(device: &IMMDevice) -> Result<Vec<(String, IAudioSessionControl2)>> {
    let mut out = Vec::new();
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let Ok(session) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            if session.GetState() == Ok(AudioSessionStateExpired) {
                continue;
            }
            if session.IsSystemSoundsSession() == S_OK {
                out.push((String::new(), session));
            } else if let Some(path) = session.GetProcessId().ok().and_then(path_of) {
                out.push((path, session));
            }
        }
    }
    Ok(out)
}

fn apps(device: &IMMDevice, names: &mut Names) -> Vec<AppVolume> {
    let mut out: Vec<AppVolume> = Vec::new();
    for (path, session) in sessions(device).unwrap_or_default() {
        let Ok(volume) = session.cast::<ISimpleAudioVolume>().and_then(|v| unsafe { v.GetMasterVolume() }) else { continue };
        let volume = percent(volume);
        // Browsers open one session per tab; show the program once.
        match out.iter_mut().find(|a| a.key == path) {
            Some(app) => app.volume = app.volume.max(volume),
            None => out.push(AppVolume { name: names.of(&path), key: path, volume }),
        }
    }
    // Stable order, system sounds last.
    out.sort_by_key(|a| (a.key.is_empty(), a.name.to_lowercase()));
    out
}

fn microphone(names: &mut Names) -> Option<Microphone> {
    let device = default_device(eCapture).ok()?;
    let muted = unsafe { endpoint_volume(eCapture).ok()?.GetMute().ok()?.as_bool() };
    let mut users: Vec<String> = sessions(&device)
        .unwrap_or_default()
        .into_iter()
        .filter(|(path, s)| !path.is_empty() && unsafe { s.GetState() } == Ok(AudioSessionStateActive))
        .map(|(path, _)| names.of(&path))
        .collect();
    users.sort();
    users.dedup();
    Some(Microphone { muted, users })
}

fn percent(scalar: f32) -> u8 {
    (scalar * 100.0).round().clamp(0.0, 100.0) as u8
}

pub fn set_volume(percent: u8) {
    if let Ok(v) = endpoint_volume(eRender) {
        unsafe {
            _ = v.SetMasterVolumeLevelScalar(percent as f32 / 100.0, std::ptr::null());
            // Raising a muted output is meant to be heard.
            if percent > 0 {
                _ = v.SetMute(false, std::ptr::null());
            }
        }
    }
}

pub fn set_app_volume(key: &str, percent: u8) {
    let Ok(device) = default_device(eRender) else { return };
    for (path, session) in sessions(&device).unwrap_or_default() {
        if path == key
            && let Ok(volume) = session.cast::<ISimpleAudioVolume>()
        {
            unsafe { _ = volume.SetMasterVolume(percent as f32 / 100.0, std::ptr::null()) };
        }
    }
}

pub fn mute_microphone(mute: bool) {
    if let Ok(v) = endpoint_volume(eCapture) {
        unsafe { _ = v.SetMute(mute, std::ptr::null()) };
    }
}

pub fn set_output(id: &str) {
    const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    let id = HSTRING::from(id);
    unsafe {
        let Ok(policy) = CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL) else { return };
        for role in [eConsole, eMultimedia, eCommunications] {
            _ = policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role);
        }
    }
}

/// Undocumented, but the only way to change the default output; the volume panel of
/// Windows and every audio switcher use it. Only the last method is called, the rest
/// keep its position in the table.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
