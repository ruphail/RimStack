use crate::rimworld::dotnet::{Assembly, Callee, Layout, Step};
use std::collections::{HashMap, HashSet};

/// The types of a mod nothing but `page` uses, and `page` itself: the mod's and its settings'.
pub(crate) fn only_for(
    page: HashSet<String>,
    assembly: &Assembly,
    layout: &Layout,
) -> HashSet<String> {
    let mut users: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (at, method) in layout.methods.iter().enumerate() {
        let user = written_in(&layout.types[method.owner].name);
        for step in assembly.steps(layout, at) {
            let Step::Call(_, Callee::Own(to)) = step else {
                continue;
            };
            let Some(to) = layout.methods.get(to) else {
                continue;
            };
            let used = written_in(&layout.types[to.owner].name);
            if used != user {
                users.entry(used).or_default().insert(user);
            }
        }
    }
    let mut found = page;
    loop {
        let before = found.len();
        for (used, by) in &users {
            if by.iter().all(|user| found.contains(*user)) {
                found.insert(used.to_string());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// The compiler puts a method's inner code in types of its own, nested in the method's.
fn written_in(type_name: &str) -> &str {
    type_name.split_once("+<").map_or(type_name, |(own, _)| own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::dotnet::build::{Builder, op};

    #[test]
    fn what_the_settings_page_alone_uses_is_for_it() {
        const CALL: u16 = 0x28;
        const METHOD: usize = 0x06;
        let mut b = Builder::new();
        let mut a_type = |name: &str, calls: &[u32]| {
            b.type_def("My", name, 0);
            let calls = calls.iter().flat_map(|to| op(CALL, METHOD, *to));
            b.method_with("Run", 0, &calls.collect::<Vec<_>>());
        };
        a_type("Settings", &[2, 4]);
        a_type("Listing", &[3]);
        a_type("Row", &[3]);
        a_type("Label", &[]);
        a_type("Window", &[4]);
        a_type("Patch", &[]);
        let dll = b.finish();
        let assembly = Assembly::read(&dll).unwrap();
        let page = ["My.Settings".to_string()].into();
        assert_eq!(
            only_for(page, &assembly, &assembly.layout()),
            ["My.Settings", "My.Listing", "My.Row"]
                .map(String::from)
                .into()
        );
        assert_eq!(written_in("My.Page+<>c__DisplayClass0_0"), "My.Page");
        assert_eq!(written_in("My.Utils+Settings"), "My.Utils+Settings");
    }
}
