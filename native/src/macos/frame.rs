//! The window has the title bar of macOS. This adds the menu, without which neither Command+C and Command+V nor Command+Q
//! would do anything, and the question before the program ends.
use objc2::{ffi,msg_send,rc::Retained,runtime::{AnyObject,Imp,Sel},sel,MainThreadMarker,MainThreadOnly};
use objc2_app_kit::{NSApplication,NSEventModifierFlags,NSMenu,NSMenuItem,NSWindow};
use objc2_foundation::{NSAppleEventDescriptor,NSAppleEventManager,NSString};
use serde_json::Value;
use tao::{platform::macos::WindowExtMacOS,window::Window};

const NO:&str="无法创建窗口菜单。";

/// The Dock, the menu, and macOS itself when the person logs out, all ask here. The page decides, as it does for the red
/// button. Logging out waits for it only while something runs. 0: not now, 1: go on.
extern "C-unwind" fn may_end(_:&AnyObject,_:Sel,app:&NSApplication)->usize{
    let leaving=NSAppleEventManager::sharedAppleEventManager().currentAppleEvent().is_some_and(|e|{
        // SAFETY: the method takes a code of four letters and returns an object or nothing.
        let why:Option<Retained<NSAppleEventDescriptor>>=unsafe{msg_send![&e,attributeDescriptorForKeyword:u32::from_be_bytes(*b"why?")]};
        why.is_some()
    });
    if leaving&&!crate::jobs::active(){return 1}
    let Some(window)=app.windows().iter().find(|w|w.isVisible()||w.isMiniaturized())else{return 1};
    if window.isMiniaturized(){window.deminiaturize(None)}
    window.makeKeyAndOrderFront(None);
    window.performClose(None);
    0
}

pub fn install(window:&Window,_:impl Fn(Value)+'static)->Result<(),String>{
    let main=MainThreadMarker::new().ok_or(NO)?;
    let app=NSApplication::sharedApplication(main);
    let delegate=app.delegate().ok_or(NO)?;
    // SAFETY: the function has the signature of applicationShouldTerminate:, which the class does not have yet.
    unsafe{
        let object:&AnyObject=delegate.as_ref();
        let act:extern "C-unwind" fn(&AnyObject,Sel,&NSApplication)->usize=may_end;
        ffi::class_addMethod(std::ptr::from_ref(object.class()).cast_mut(),sel!(applicationShouldTerminate:),
            std::mem::transmute::<_,Imp>(act),c"Q@:@".as_ptr());
    }
    // It is asked once which methods it has.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));

    let bar=NSMenu::new(main);
    let menu=|title:&str,rows:&[(&str,Sel,&str)]|{
        let menu=NSMenu::initWithTitle(NSMenu::alloc(main),&NSString::from_str(title));
        for (name,act,key) in rows{
            if name.is_empty(){menu.addItem(&NSMenuItem::separatorItem(main));continue}
            // SAFETY: every action below is one of AppKit that takes its sender.
            let item=unsafe{NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(main),&NSString::from_str(name),Some(*act),&NSString::from_str(key))};
            if *act==sel!(hideOtherApplications:){item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command|NSEventModifierFlags::Option)}
            menu.addItem(&item);
        }
        let top=NSMenuItem::new(main);
        top.setSubmenu(Some(&menu));
        bar.addItem(&top);
        menu
    };
    let line=("",sel!(undo:),"");
    menu("LabTwin",&[("隐藏 LabTwin",sel!(hide:),"h"),("隐藏其他",sel!(hideOtherApplications:),"h"),("全部显示",sel!(unhideAllApplications:),""),
        line,("退出 LabTwin",sel!(terminate:),"q")]);
    menu("编辑",&[("撤销",sel!(undo:),"z"),("重做",sel!(redo:),"Z"),line,("剪切",sel!(cut:),"x"),("拷贝",sel!(copy:),"c"),
        ("粘贴",sel!(paste:),"v"),("全选",sel!(selectAll:),"a")]);
    let windows=menu("窗口",&[("最小化",sel!(performMiniaturize:),"m"),("缩放",sel!(performZoom:),""),line,("关闭",sel!(performClose:),"w")]);
    app.setMainMenu(Some(&bar));
    app.setWindowsMenu(Some(&windows));
    // SAFETY: the pointer is the NSWindow of a window that is there.
    let own:Retained<NSWindow>=unsafe{Retained::retain(window.ns_window().cast())}.ok_or(NO)?;
    // A second tab would hold a window that does not exist.
    let _:()=unsafe{msg_send![&own,setTabbingMode:2isize]};
    Ok(())
}
/// Nothing lies over the page here.
pub fn raise(_:&Window){}
/// The page draws no title bar of its own.
pub fn caption(_:&Window)->Option<Value>{None}
