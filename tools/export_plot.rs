// Compile alongside the unmodified standalone style module from zlc-plot.
// Resolve the public Rust API, including derived values, without parsing Rust source.
#[allow(dead_code)]
mod style;
use style::{PlotStyle, RcValue};

fn main() {
    let s = PlotStyle::default();
    let p = &s.palette;
    let a = &s.artists;
    let r = &s.render;
    println!("{{\"cycle\":{:?},\"pulses\":{:?},\"brackets\":{:?},",p.line_cycle(),p.pulse_cycle,p.bracket_cycle);
    println!("\"alpha\":{},\"fit\":[{:?},{},{}],\"threshold\":[{:?},{},{}],",
             a.curve.alpha,a.curve_fit_line.color,a.curve_fit_line.linewidth,a.curve_fit_line.alpha,
             a.threshold_line.color,a.threshold_line.linewidth,a.threshold_line.alpha);
    println!("\"uncertainty\":[{},{},{}],\"guide\":{:?},\"histogram\":[{:?},{}],",
             r.uncertainty_bar_alpha,r.uncertainty_bar_linewidth,r.uncertainty_bar_capsize_pt,
             p.guide,p.hist_fill,a.histogram_fill_alpha);
    println!("\"rc\":{{");
    for (i,(key,value)) in s.rc_params.iter().chain(s.derived_rc_params().iter()).enumerate(){
        if i!=0 {print!(",");}
        print!("{key:?}:");
        match value{
            RcValue::Text(v)=>println!("{v:?}"),
            RcValue::Flag(v)=>println!("{v}"),
            RcValue::Number(v)=>println!("{v}"),
            RcValue::Integer(v)=>println!("{v}"),
            RcValue::Texts(v)=>println!("{v:?}"),
        }
    }
    println!("}}}}");
}
