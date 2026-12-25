//! The page draws the title bar with its three buttons, as on Windows, and this answers the pointer there. It also adds the
//! menu, without which neither Command+C and Command+V nor Command+Q would do anything, and the question before the program ends.
use std::cell::{OnceCell,RefCell};
use objc2::{define_class,ffi,msg_send,rc::Retained,runtime::{AnyObject,Imp,Sel},sel,AnyThread,DefinedClass,MainThreadMarker,MainThreadOnly};
use objc2_app_kit::{NSApplication,NSAutoresizingMaskOptions,NSEvent,NSEventModifierFlags,NSMenu,NSMenuItem,NSTrackingArea,
    NSTrackingAreaOptions,NSView,NSWindow,NSWindowCollectionBehavior,NSWindowDidResizeNotification};
use objc2_foundation::{NSAppleEventDescriptor,NSAppleEventManager,NSNotification,NSNotificationCenter,NSPoint,NSRect,NSSize,NSString};
use serde_json::Value;
use tao::{platform::macos::{WindowBuilderExtMacOS,WindowExtMacOS},window::{Theme,UserAttentionType,Window,WindowBuilder}};
use crate::caption::{BAR,Button,Caption};

const NO:&str="无法创建窗口菜单。";
/// A task needs its owner. The icon in the Dock moves until LabTwin is in front, another way would show it for a second only.
pub const CALL:UserAttentionType=UserAttentionType::Critical;

/// The Dock, the menu, and macOS itself when the person logs out, all ask here. The page decides, as it does for its own
/// button. Logging out waits for it only while something runs. 0: not now, 1: go on.
extern "C-unwind" fn may_end(_:&AnyObject,_:Sel,app:&NSApplication)->usize{
    let leaving=NSAppleEventManager::sharedAppleEventManager().currentAppleEvent().is_some_and(|e|{
        // SAFETY: the method takes a code of four letters and returns an object or nothing.
        let why:Option<Retained<NSAppleEventDescriptor>>=unsafe{msg_send![&e,attributeDescriptorForKeyword:u32::from_be_bytes(*b"why?")]};
        why.is_some()
    });
    if leaving&&!crate::jobs::active(){return 1}
    let Some(window)=BAND.with(|b|b.get().and_then(|band|band.window()))else{return 1};
    if app.isHidden(){app.unhide(None)}
    if window.isMiniaturized(){window.deminiaturize(None)}
    window.makeKeyAndOrderFront(None);
    window.performClose(None);
    0
}

define_class!(
    /// It lies over the title bar of the page.
    // SAFETY: NSView asks nothing of the classes that are made from it, and this one has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "LabTwinBand"]
    #[ivars = RefCell<Caption>]
    struct Band;
    impl Band{
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self,_:Option<&NSEvent>)->bool{true}
        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self,event:&NSEvent){self.over(event)}
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self,event:&NSEvent){self.over(event)}
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self,event:&NSEvent){self.over(event)}
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self,_:&NSEvent){self.ivars().borrow_mut().set(None,None)}
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self,event:&NSEvent){
            let button=self.button(event);
            if button.is_some(){return self.ivars().borrow_mut().set(button,button)}
            let Some(window)=self.window()else{return};
            if event.clickCount()==2{window.zoom(None)}else{window.performWindowDragWithEvent(event)}
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self,event:&NSEvent){
            let done=self.ivars().borrow_mut().release(self.button(event));
            let Some(window)=self.window()else{return};
            match done{
                Some(Button::Minimize)=>window.miniaturize(None),
                Some(Button::Maximize)=>window.zoom(None),
                Some(Button::Close)=>window.performClose(None),
                None=>{}
            }
        }
        #[unsafe(method(resized:))]
        fn resized(&self,_:&NSNotification){
            if let Some(window)=self.window(){self.ivars().borrow_mut().resized(window.isZoomed())}
        }
    }
);
impl Band{
    fn over(&self,event:&NSEvent){
        let mut caption=self.ivars().borrow_mut();
        let pressed=caption.pressed;
        caption.set(self.button(event),pressed);
    }
    fn button(&self,event:&NSEvent)->Option<Button>{
        let (at,size)=(self.convertPoint_fromView(event.locationInWindow(),None),self.bounds().size);
        // The topmost row of a view that is not flipped is its height, the lowest 1.
        if at.y<=0.||at.y>size.height||at.x<0.||at.x>=size.width{return None}
        Button::at(at.x as i32,size.width as i32,1)
    }
}
thread_local!{static BAND:OnceCell<Retained<Band>>=const{OnceCell::new()}}

/// The page is light, also where macOS is dark. A window as large as the screen is all there is, as on Windows.
pub fn shape(window:WindowBuilder)->WindowBuilder{
    window.with_theme(Some(Theme::Light)).with_titlebar_transparent(true).with_title_hidden(true).with_titlebar_buttons_hidden(true)
        .with_fullsize_content_view(true)
}
// SAFETY: the pointer is the NSWindow of a window that is there.
fn native(window:&Window)->Option<Retained<NSWindow>>{unsafe{Retained::retain(window.ns_window().cast())}}

pub fn install(window:&Window,notify:impl Fn(Value)+'static)->Result<(),String>{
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
    let own=native(window).ok_or(NO)?;
    // A second tab would hold a window that does not exist.
    let _:()=unsafe{msg_send![&own,setTabbingMode:2isize]};
    own.setCollectionBehavior(own.collectionBehavior()|NSWindowCollectionBehavior::FullScreenNone);
    let same=own.clone();
    let width=move||(same.frame().size.width*same.backingScaleFactor()) as i32;
    let band=Band::alloc(main).set_ivars(RefCell::new(Caption::new(notify,width)));
    // SAFETY: views are made this way, the band has the method that it is to hear by, and both live as long as the program.
    unsafe{
        let band:Retained<Band>=msg_send![super(band),init];
        let whole=NSTrackingAreaOptions::MouseEnteredAndExited|NSTrackingAreaOptions::MouseMoved|NSTrackingAreaOptions::ActiveAlways|NSTrackingAreaOptions::InVisibleRect;
        band.addTrackingArea(&NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(),band.bounds(),whole,Some(&band),None));
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&band,sel!(resized:),Some(NSWindowDidResizeNotification),Some(&own));
        BAND.with(|b|b.set(band)).map_err(|_|NO)?;
    }
    Ok(())
}
/// Keep the band above the page once the page is there. macOS keeps it in its place from then on.
pub fn raise(window:&Window){
    let Some(page)=native(window).and_then(|own|own.contentView())else{return};
    BAND.with(|b|if let Some(band)=b.get(){
        let (size,high)=(page.bounds().size,f64::from(BAR));
        let (top,free)=if page.isFlipped(){(0.,NSAutoresizingMaskOptions::ViewMaxYMargin)}else{(size.height-high,NSAutoresizingMaskOptions::ViewMinYMargin)};
        band.setFrame(NSRect::new(NSPoint::new(0.,top),NSSize::new(size.width,high)));
        band.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable|free);
        page.addSubview(band);
    });
}
/// The title bar's state for a page that has just loaded.
pub fn caption(_:&Window)->Option<Value>{BAND.with(|b|b.get().map(|band|band.ivars().borrow().message()))}
