//! UI Automation in the short-lived desktop MCP process.
//! No value/text extraction, no password controls, no desktop-wide tree.
use serde_json::{json, Value};

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Win32::{
        Foundation::HWND,
        System::{Com::*, Ole::*},
        UI::Accessibility::*,
    };
    struct Com;
    impl Com {
        fn new() -> Result<Self, String> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
                .map_err(|_| "Не удалось запустить UI Automation")?;
            Ok(Self)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    fn runtime_id(e: &IUIAutomationElement) -> Option<Vec<i32>> {
        unsafe {
            let array = e.GetRuntimeId().ok()?;
            if array.is_null() {
                return None;
            }
            let result = (|| {
                if SafeArrayGetDim(array) != 1 {
                    return None;
                }
                let lo = SafeArrayGetLBound(array, 1).ok()?;
                let hi = SafeArrayGetUBound(array, 1).ok()?;
                if !(1..=32).contains(&i64::from(hi).checked_sub(i64::from(lo))?.checked_add(1)?) {
                    return None;
                }
                let mut result = Vec::new();
                for i in lo..=hi {
                    let mut v = 0i32;
                    SafeArrayGetElement(array, &i, (&mut v as *mut i32).cast()).ok()?;
                    result.push(v);
                }
                Some(result)
            })();
            let _ = SafeArrayDestroy(array);
            result
        }
    }
    fn metadata(e: &IUIAutomationElement, pid: u32) -> Option<Value> {
        unsafe {
            if e.CurrentProcessId().ok()? != pid as i32
                || e.CurrentIsPassword().ok()?.as_bool()
                || e.CurrentIsOffscreen().ok()?.as_bool()
                || !e.CurrentIsEnabled().ok()?.as_bool()
            {
                return None;
            }
            let kind = e.CurrentControlType().ok()?;
            let (kind, name) = if kind == UIA_ButtonControlTypeId {
                e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .ok()?;
                ("button", e.CurrentName().ok()?.to_string())
            } else if kind == UIA_EditControlTypeId {
                let pattern = e
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()?;
                if pattern.CurrentIsReadOnly().ok()?.as_bool() {
                    return None;
                }
                // Some providers expose field contents as Name. Do not query it.
                ("edit", "Поле ввода".to_owned())
            } else {
                return None;
            };
            if name.len() > 512 {
                return None;
            }
            let id = runtime_id(e)?;
            let automation_id = e.CurrentAutomationId().ok()?.to_string();
            if automation_id.len() > 512 {
                return None;
            }
            Some(json!({"id":id,"kind":kind,"name":name,"automation_id":automation_id}))
        }
    }
    fn scan(
        root: &IUIAutomationElement,
        walker: &IUIAutomationTreeWalker,
        pid: u32,
    ) -> Vec<(Value, IUIAutomationElement)> {
        let mut stack = Vec::new();
        if let Ok(first) = unsafe { walker.GetFirstChildElement(root) } {
            stack.push((first, 1));
        }
        let mut result = Vec::new();
        let mut visited = 0;
        while let Some((e, depth)) = stack.pop() {
            visited += 1;
            if visited > 256 || result.len() >= 64 {
                break;
            }
            if let Ok(next) = unsafe { walker.GetNextSiblingElement(&e) } {
                stack.push((next, depth));
            }
            // Never descend into foreign-process or password subtrees.
            if unsafe { e.CurrentProcessId().ok() } != Some(pid as i32)
                || unsafe { e.CurrentIsPassword().ok().map(|v| v.as_bool()) } != Some(false)
            {
                continue;
            }
            if depth < 12 {
                if let Ok(child) = unsafe { walker.GetFirstChildElement(&e) } {
                    stack.push((child, depth + 1));
                }
            }
            if let Some(info) = metadata(&e, pid) {
                result.push((info, e));
            }
        }
        result
    }
    pub fn run(
        handle: usize,
        pid: u32,
        expected: Option<&Value>,
        text: Option<&str>,
        recheck: impl Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        let _com = Com::new()?;
        let api: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| "UI Automation недоступен")?;
        let root = unsafe { api.ElementFromHandle(HWND(handle as *mut _)) }
            .map_err(|_| "Окно недоступно для UI Automation")?;
        if unsafe { root.CurrentProcessId().ok() } != Some(pid as i32) {
            return Err("Процесс окна изменился".into());
        }
        let walker =
            unsafe { api.ControlViewWalker() }.map_err(|_| "Дерево элементов недоступно")?;
        let elements = scan(&root, &walker, pid);
        recheck()?;
        let Some(expected) = expected else {
            return Ok(json!(elements
                .into_iter()
                .map(|(v, _)| v)
                .collect::<Vec<_>>()));
        };
        let mut matches = elements.into_iter().filter(|(v, _)| v == expected);
        let (_, element) = matches
            .next()
            .ok_or("Элемент изменился. Обновите список.")?;
        if matches.next().is_some() || metadata(&element, pid).as_ref() != Some(expected) {
            return Err("Элемент неоднозначен или изменился".into());
        }
        recheck()?;
        unsafe {
            match (expected["kind"].as_str(), text) {
                (Some("button"), None) => element
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .and_then(|p| p.Invoke())
                    .map_err(|_| "UI Automation отклонил действие")?,
                (Some("edit"), Some(text)) => {
                    let pattern = element
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .map_err(|_| "Поле недоступно")?;
                    if pattern
                        .CurrentIsReadOnly()
                        .map_err(|_| "Не удалось проверить поле")?
                        .as_bool()
                        || element
                            .CurrentIsPassword()
                            .map_err(|_| "Не удалось проверить поле")?
                            .as_bool()
                    {
                        return Err("Защищённое поле".into());
                    }
                    pattern
                        .SetValue(&windows::core::BSTR::from(text))
                        .map_err(|_| "UI Automation отклонил ввод")?;
                }
                _ => return Err("Действие не соответствует типу элемента".into()),
            }
        }
        Ok(json!("UI Automation принял действие"))
    }
}
#[cfg(windows)]
pub use platform::run;
#[cfg(not(windows))]
pub fn run(
    _: usize,
    _: u32,
    _: Option<&Value>,
    _: Option<&str>,
    _: impl Fn() -> Result<(), String>,
) -> Result<Value, String> {
    Err("Доступно только в Windows".into())
}
