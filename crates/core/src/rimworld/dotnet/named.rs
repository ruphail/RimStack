use super::{
    Assembly, FIELD, Layout, MEMBER_REF, METHOD_DEF, METHOD_SPEC, TYPE_DEF, TYPE_REF, compressed,
    u16_at,
};
use std::collections::HashSet;

/// ELEMENT_TYPE_VALUETYPE and ELEMENT_TYPE_CLASS, each followed by a coded type.
const NAMED_TYPE: [u8; 2] = [0x11, 0x12];
/// The calling convention a generic method's type arguments are stored under.
const GENERIC_INSTANCE: u8 = 0x0a;

impl Assembly<'_> {
    /// The types given to this assembly's own generic methods, as (the method's type, the type
    /// given): `Scribe_Defs.Look<ThingDef>` is ("Verse.Scribe_Defs", "Verse.ThingDef").
    pub fn given_types(&self, layout: &Layout) -> HashSet<(String, String)> {
        self.given_by(|(table, method)| {
            let at = method.checked_sub(1).filter(|_| table == METHOD_DEF)?;
            Some(layout.types[layout.methods.get(at)?.owner].name.clone())
        })
    }

    /// The same of other assemblies' generic methods.
    pub fn given_outside(&self) -> HashSet<(String, String)> {
        self.given_by(|(table, method)| {
            let of = (table == MEMBER_REF).then(|| self.coded(MEMBER_REF, method, 0))?;
            self.type_name(of?)
        })
    }

    fn given_by(
        &self,
        owner: impl Fn((usize, usize)) -> Option<String>,
    ) -> HashSet<(String, String)> {
        let given = |row: usize| {
            let owner = owner(self.coded(METHOD_SPEC, row, 0)?)?;
            let types = self.type_arguments(self.blob(METHOD_SPEC, row, 1)?);
            Some(types.into_iter().map(move |given| (owner.clone(), given)))
        };
        let rows = 1..=self.rows[METHOD_SPEC];
        rows.filter_map(given).flatten().collect()
    }

    /// Up to the first that is not a plain named type.
    fn type_arguments(&self, blob: &[u8]) -> Vec<String> {
        let mut found = Vec::new();
        let Some((&GENERIC_INSTANCE, rest)) = blob.split_first() else {
            return found;
        };
        let Some((count, used)) = compressed(rest) else {
            return found;
        };
        let mut rest = &rest[used..];
        for _ in 0..count {
            let Some((kind, coded)) = rest.split_first() else {
                break;
            };
            let Some((coded, used)) = compressed(coded).filter(|_| NAMED_TYPE.contains(kind))
            else {
                break;
            };
            let table = [TYPE_DEF, TYPE_REF].get(coded & 3);
            found.extend(table.and_then(|table| self.type_name((*table, coded >> 2))));
            rest = &rest[1 + used..];
        }
        found
    }

    /// The names its fields have and the texts in its code: a `DefOf` field has its def's name.
    pub fn names(&self) -> HashSet<String> {
        let fields = (1..=self.rows[FIELD]).filter_map(|row| self.name(FIELD, row, 1));
        let mut found: HashSet<String> = fields.map(String::from).collect();
        // The heap starts with an empty text, then each has its length before it.
        let mut rest = self.user_strings.get(1..).unwrap_or_default();
        while let Some((length, used)) = compressed(rest) {
            let Some(text) = rest.get(used..used + length) else {
                break;
            };
            let units: Vec<u16> = (0..length / 2)
                .filter_map(|at| u16_at(text, at * 2).map(|unit| unit as u16))
                .collect();
            found.extend(String::from_utf16(&units).ok().filter(|t| !t.is_empty()));
            rest = &rest[used + length..];
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::super::build::{Builder, op};
    use super::super::il;
    use super::*;

    #[test]
    fn the_types_a_generic_method_is_given_are_read() {
        let mut b = Builder::new();
        let outside = b.type_ref("UnityEngine", "Color");
        let saver = b.type_def("Verse", "Scribe_Defs", 0);
        b.method("Look", &[0x10, 1, 1, 0x01, 0x1e, 0]);
        let def = b.type_def("Verse", "ThingDef", 0);
        let given = |b: &mut Builder, blob: &[u8]| {
            let blob = b.blob(blob);
            b.row(METHOD_SPEC, &[1 << 1, blob]);
        };
        given(&mut b, &[0x0a, 1, 0x12, (def << 2) as u8]);
        given(
            &mut b,
            &[
                0x0a,
                2,
                0x11,
                (outside << 2 | 1) as u8,
                0x12,
                (saver << 2) as u8,
            ],
        );
        given(&mut b, &[0x0a, 1, 0x08]);
        given(&mut b, &[0x0a, 9, 0x12]);
        let dll = b.finish();
        let assembly = Assembly::read(&dll).unwrap();
        let pair = |given: &str| ("Verse.Scribe_Defs".to_string(), given.to_string());
        assert_eq!(
            assembly.given_types(&assembly.layout()),
            ["Verse.ThingDef", "UnityEngine.Color", "Verse.Scribe_Defs"]
                .map(pair)
                .into()
        );
    }

    #[test]
    fn the_types_it_gives_the_game_s_generic_methods_are_read() {
        let mut b = Builder::new();
        let saver = b.type_ref("Verse", "Scribe_Defs");
        let look = b.member_ref(saver, "Look");
        let def = b.type_def("My", "AspirationDef", 0);
        let blob = b.blob(&[0x0a, 1, 0x12, (def << 2) as u8]);
        b.row(METHOD_SPEC, &[look << 1 | 1, blob]);
        let dll = b.finish();
        let assembly = Assembly::read(&dll).unwrap();
        let pair = ("Verse.Scribe_Defs".into(), "My.AspirationDef".into());
        assert_eq!(assembly.given_outside(), [pair].into());
        assert!(assembly.given_types(&assembly.layout()).is_empty());
    }

    #[test]
    fn a_def_is_asked_for_by_a_field_or_a_text() {
        let mut b = Builder::new();
        let text = b.user_string("My_Job");
        b.type_def("My", "DefOf", 0);
        b.field("My_Key");
        b.method_with("Get", 0, &op(il::LDSTR, 0x70, text));
        let dll = b.finish();
        let names = Assembly::read(&dll).unwrap().names();
        assert!(names.contains("My_Key") && names.contains("My_Job"));
        assert!(!names.contains("DefOf") && !names.contains("Get"));
    }
}
