//! `memory.hook` against a real detour (Windows targets; under Wine:
//! `cargo test --target x86_64-pc-windows-gnu --test address_hooks --no-run`, then run the exe).
#![cfg(windows)]

use std::hint::black_box;

/// `a + 3 * b`, too long to inline and long enough to detour.
#[inline(never)]
extern "C" fn hook_target(a: usize, b: usize) -> usize {
    let mut x = a;
    for _ in 0..3 {
        x = black_box(x).wrapping_add(b);
    }
    x
}

#[test]
fn handlers_chain_nest_and_keep_original_to_their_own_call() {
    let lua = tempest_scripting::lua();
    let target = hook_target as extern "C" fn(usize, usize) -> usize as usize;
    lua.globals().set("target", target as i64).unwrap();
    lua.load(
        r#"
        local call = function(a, b) return memory.call(target, a, b) end
        assert(call(1, 2) == 7)

        -- nil: the call goes through untouched; a number replaces the result.
        local id = memory.hook(target, function(orig, a, b) end, { args = 2 })
        assert(call(1, 2) == 7)
        memory.unhook(id)
        id = memory.hook(target, function(orig, a, b) assert(a == 1 and b == 2) return 99 end, { args = 2 })
        assert(call(1, 2) == 99)
        memory.unhook(id)
        assert(call(1, 2) == 7)

        -- original(...): missing or nil arguments keep the incoming ones.
        id = memory.hook(target, function(orig, a, b) return orig(10) + 1 end, { args = 2 })
        assert(call(1, 2) == 17)
        memory.unhook(id)
        id = memory.hook(target, function(orig, a, b) return orig(nil, 5) end, { args = 2 })
        assert(call(1, 2) == 16)
        memory.unhook(id)
        -- Called, and nothing returned: the caller gets what original returned.
        id = memory.hook(target, function(orig, a, b) orig(a, 5) end, { args = 2 })
        assert(call(1, 2) == 16)
        memory.unhook(id)

        -- original is only valid while its handler runs.
        local saved
        id = memory.hook(target, function(orig, a, b) saved = orig end, { args = 2 })
        assert(call(1, 2) == 7)
        local ok, err = pcall(saved, 1, 2)
        assert(not ok and tostring(err):find("only valid while", 1, true), tostring(err))
        memory.unhook(id)
        ok = pcall(saved, 1, 2)
        assert(not ok)

        -- Two hooks on one address: the newest runs first and reaches the older through original.
        local older = memory.hook(target, function(orig, a, b) return orig(a + 1, b) end, { args = 2 })
        local newer = memory.hook(target, function(orig, a, b) return orig(a, b) * 2 end, { args = 2 })
        assert(call(1, 2) == 16)
        memory.unhook(newer)
        assert(call(1, 2) == 8)
        memory.unhook(older)

        -- A handler whose own work calls the hooked function again: the inner call
        -- has its own original, and the outer one still continues the outer call.
        local depth = 0
        id = memory.hook(target, function(orig, a, b)
            if depth > 0 then return orig(a, b) + 1000 end
            depth = depth + 1
            local inner = call(100, 1)
            depth = depth - 1
            return orig(a, b) + inner
        end, { args = 2 })
        assert(call(1, 2) == 7 + 1103)
        assert(call(1, 2) == 7 + 1103)
        memory.unhook(id)
        assert(call(1, 2) == 7)

        -- A failing handler passes the call through.
        id = memory.hook(target, function() error("boom") end, { args = 2 })
        assert(call(1, 2) == 7)
        memory.unhook(id)
        "#,
    )
    .exec()
    .unwrap();
}
