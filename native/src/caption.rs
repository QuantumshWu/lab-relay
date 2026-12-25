//! The title bar that the page draws: where its buttons are and what the page hears about them. The same on every system,
//! where `os::frame` only listens to the pointer and moves the window.
use serde_json::{Value,json};

/// TitleBarBase.setFixedHeight(32) and TitleBarButton.setFixedSize(46, 32), in Qt px.
pub const BAR:i32=32;
const BUTTON:i32=46;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Button{Minimize,Maximize,Close}

impl Button{
    /// The button at `x` of a band that is `width` wide. `ratio` of their units make one Qt px.
    pub fn at(x:i32,width:i32,ratio:i32)->Option<Button>{
        let button=BUTTON*ratio;
        if x>=width-button{Some(Button::Close)}else if x>=width-2*button{Some(Button::Maximize)}
        else if x>=width-3*button{Some(Button::Minimize)}else{None}
    }
    fn word(self)->&'static str{match self{Button::Minimize=>"minimize",Button::Maximize=>"maximize",Button::Close=>"close"}}
}

/// What the page paints (`window.receiveCaption`). `width` tells the window's, in device px: the page's own can be a device px
/// or two wider (Chromium ceils it to whole CSS px), and v2's buttons stand at the window's right edge.
pub struct Caption{notify:Box<dyn Fn(Value)>,width:Box<dyn Fn()->i32>,pub pressed:Option<Button>,hover:Option<Button>,maximized:bool}

impl Caption{
    pub fn new(notify:impl Fn(Value)+'static,width:impl Fn()->i32+'static)->Caption{
        Caption{notify:Box::new(notify),width:Box::new(width),pressed:None,hover:None,maximized:false}
    }
    pub fn message(&self)->Value{
        json!({"hover":self.hover.map(Button::word),"pressed":self.pressed.map(Button::word),"maximized":self.maximized,"width":(self.width)()})
    }
    pub fn set(&mut self,hover:Option<Button>,pressed:Option<Button>){
        if (hover,pressed)!=(self.hover,self.pressed){(self.hover,self.pressed)=(hover,pressed);(self.notify)(self.message());}
    }
    /// The button that is let go here was pressed here.
    pub fn release(&mut self,hover:Option<Button>)->Option<Button>{
        let done=hover.filter(|_|hover==self.pressed);
        self.set(hover,None);
        done
    }
    /// MaximizeButton.setMaxState: a new glyph starts in its normal face.
    pub fn resized(&mut self,maximized:bool){
        if maximized!=self.maximized{(self.maximized,self.hover,self.pressed)=(maximized,None,None)}
        (self.notify)(self.message());
    }
}
