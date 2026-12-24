//! Runs jj (Jujutsu).

use std::cell::RefCell;
use std::collections::HashMap;

use crate::git::LineChanges;
use crate::js;
use crate::system::{Invocation, System};

pub struct Jj<'a> {
    system: &'a dyn System,
    cwd: Option<&'a str>,
    /// What the commands of this render printed. Unlike the original, which runs
    /// them for each widget again.
    outputs: RefCell<HashMap<String, Option<String>>>,
}

impl<'a> Jj<'a> {
    pub fn new(system: &'a dyn System, cwd: Option<&'a str>) -> Self {
        Jj {
            system,
            cwd,
            outputs: RefCell::default(),
        }
    }

    /// The top directory of the workspace. jj finds it from the nearest .jj above,
    /// past a git repository's own root.
    pub fn root(&self) -> Option<String> {
        self.run(&["root"]).filter(|root| !root.is_empty())
    }

    /// The first line of the description, which can be empty.
    pub fn description(&self) -> Option<String> {
        self.show("@", "description.first_line()")
    }

    /// The shortest prefix of the change ID that no other change has.
    pub fn change_id(&self) -> Option<String> {
        self.show("@", "change_id.shortest()")
            .filter(|id| !id.is_empty())
    }

    /// The nearest bookmarks, of this change or the ones before it. Marked as jj does
    /// when they differ from their remote or are in conflict.
    pub fn bookmarks(&self) -> Vec<String> {
        // One line for each head, whose bookmarks would run together
        let output = self.show("heads(::@ & bookmarks())", r#"bookmarks ++ "\n""#);
        let output = output.unwrap_or_default();
        let names = output.split(js::is_whitespace);
        let names = names.filter(|name| !name.is_empty());
        names.map(str::to_owned).collect()
    }

    /// The name of the workspace.
    pub fn workspace(&self) -> Option<String> {
        // With a line break of its own, as jj takes one from the original
        let template = "if(target.current_working_copy(), name ++ \"\n\")";
        let output = self.run(&["workspace", "list", "--template", template])?;
        let mut names = output.split('\n').map(js::trim);
        names.find(|name| !name.is_empty()).map(str::to_owned)
    }

    /// None when jj fails, as in the original.
    pub fn line_changes(&self) -> LineChanges {
        let stat = self.run(&["diff", "--stat"]).unwrap_or_default();
        // After a line for each file, whose name can look like the last one
        LineChanges::parse(stat.lines().next_back().unwrap_or_default())
    }

    fn show(&self, revisions: &str, template: &str) -> Option<String> {
        self.run(&["log", "--no-graph", "-r", revisions, "-T", template])
    }

    /// The output without trailing whitespace, or `None` when jj fails.
    fn run(&self, args: &[&str]) -> Option<String> {
        let mut outputs = self.outputs.borrow_mut();
        let output = outputs.entry(args.join("\0")).or_insert_with(|| {
            // The user's config can ask for colors even without a terminal
            let args = [&["--color=never"], args].concat();
            let output = self.system.run(&Invocation {
                cwd: self.cwd,
                ..Invocation::new("jj", &args)
            });
            Some(js::trim_end(&output.ok()?).to_owned())
        });
        output.clone()
    }
}
