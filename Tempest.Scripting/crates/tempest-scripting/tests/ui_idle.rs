//! No UI frame is built while nothing draws: a Present then costs the game
//! thread nothing, and frames start again with the first draw handler.
use tempest_scripting::overlay;

#[test]
fn frames_stop_without_draw_handlers_and_resume_with_one() {
    let lua = tempest_scripting::lua();
    let eval = |src: &str| lua.load(src).eval::<mlua::Value>().expect(src);
    let number = |src: &str| lua.load(src).eval::<i64>().expect(src);
    assert!(eval("return tempest._ui_headless(1280, 720)").as_boolean().unwrap());
    // What every Present does, then the game thread's next event.
    let frames = |n: usize| {
        for _ in 0..n {
            overlay::request_frame();
            overlay::maybe_build_frame();
        }
    };
    let built = || number("return ui.stats().built");
    let vertices = || number("return ui.stats().vertices");

    eval("_G.line = ui.on_draw(function() ui.fg.line(0, 0, 10, 10, 0xffffffff, 1) end) return true");
    frames(3);
    assert_eq!(built(), 3);
    assert!(vertices() > 0 && !overlay::idle());
    // Without a Present asking, nothing is built.
    overlay::maybe_build_frame();
    assert_eq!(built(), 3);

    // The handler goes: two more frames let ImGui settle, then none, and the
    // frame that was parked for the render thread is gone.
    eval("ui.off_draw(_G.line) return true");
    frames(10);
    assert_eq!(built(), 5);
    assert!(overlay::idle());
    assert_eq!(vertices(), 0);

    // The UI holding the mouse draws its cursor: frames, handlers or not.
    eval("tempest._ui_capture(true) return true");
    frames(4);
    assert_eq!(built(), 9);
    assert!(!overlay::idle());
    eval("tempest._ui_capture(false) return true");
    frames(10);
    assert_eq!(built(), 11);
    assert!(overlay::idle() && eval("return tempest._ui_idle()").as_boolean().unwrap());

    // A mod's handlers dropped by its reload count too.
    eval("tempest._with_mod('drawer', function() ui.on_draw(function() ui.fg.line(0, 0, 10, 10, 0xffffffff, 1) end) end) return true");
    frames(2);
    assert_eq!(built(), 13);
    assert!(vertices() > 0 && !overlay::idle());
    eval("ui._forget('drawer') return true");
    frames(10);
    assert_eq!(built(), 15);
    assert!(overlay::idle());
}
