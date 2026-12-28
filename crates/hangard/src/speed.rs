//! Keeps the agents and everything they start off Windows' power throttling.
//!
//! Windows runs a program with no window of its own as background work, on the processor's few
//! efficiency cores. Every agent, command and dev server Hangar starts is one, so together they
//! crowd those cores while the fast ones sit idle. A program can be taken off throttling from
//! outside, but what it starts afterwards is throttled again, so the whole tree is followed.

use hangar_core::platform::process::{Process, Processes, system};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// How often new processes are looked for. A command shorter than this may end throttled.
const EVERY: Duration = Duration::from_millis(250);

/// Follows the processes of Hangar and of Portless Studio, which runs the dev servers.
pub fn keep_fast() {
    let me = std::process::id();
    let mut seen = Seen::default();
    loop {
        let table = system();
        let all = table.all();
        let new = seen.new_in_trees(&all, |p| {
            p.pid == me || p.name == "hangar-next" || (p.name == "node" && is_studio(&table, p.pid))
        });
        for pid in new {
            hangar_core::platform::process::run_unthrottled(pid);
        }
        std::thread::sleep(EVERY);
    }
}

fn is_studio(table: &impl Processes, pid: u32) -> bool {
    table.cmdline(pid).is_some_and(|args| args.iter().any(|a| a.contains("portless-studio")))
}

/// The processes already looked at, by pid and parent so a reused pid counts as new, and
/// whether each one is the top of a tree to follow.
#[derive(Default)]
struct Seen {
    roots: HashMap<(u32, u32), bool>,
    done: HashSet<(u32, u32)>,
}

impl Seen {
    /// The processes of the followed trees that were not returned before. `is_root` is asked
    /// once per process, since it may read another process's memory.
    fn new_in_trees(&mut self, all: &[Process], is_root: impl Fn(&Process) -> bool) -> Vec<u32> {
        let now: HashSet<(u32, u32)> = all.iter().map(|p| (p.pid, p.parent)).collect();
        self.roots.retain(|key, _| now.contains(key));
        self.done.retain(|key| now.contains(key));
        let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
        let mut todo = Vec::new();
        for p in all {
            children.entry(p.parent).or_default().push(p);
            if *self.roots.entry((p.pid, p.parent)).or_insert_with(|| is_root(p)) {
                todo.push(p);
            }
        }
        let mut visited = HashSet::new();
        let mut new = Vec::new();
        while let Some(p) = todo.pop() {
            if !visited.insert(p.pid) {
                continue;
            }
            if self.done.insert((p.pid, p.parent)) {
                new.push(p.pid);
            }
            todo.extend(children.get(&p.pid).into_iter().flatten());
        }
        new.sort_unstable();
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, parent: u32, name: &str) -> Process {
        Process { pid, parent, name: name.into() }
    }

    #[test]
    fn only_new_processes_of_the_followed_trees_are_returned() {
        let mut seen = Seen::default();
        let root = |p: &Process| p.name == "hangard";
        let mut all = vec![
            process(0, 0, "idle"),
            process(10, 1, "hangard"),
            process(11, 10, "bash"),
            process(12, 11, "claude"),
            process(20, 1, "chrome"),
        ];
        assert_eq!(seen.new_in_trees(&all, root), vec![10, 11, 12]);
        assert!(seen.new_in_trees(&all, root).is_empty());
        all.push(process(13, 12, "node"));
        assert_eq!(seen.new_in_trees(&all, root), vec![13]);
        // Pid 13 ends and is given to another command.
        all.pop();
        assert!(seen.new_in_trees(&all, root).is_empty());
        all.push(process(13, 11, "git"));
        assert_eq!(seen.new_in_trees(&all, root), vec![13]);
    }

    #[test]
    fn parents_that_form_a_loop_end() {
        let all = [process(5, 6, "hangard"), process(6, 5, "bash")];
        let mut seen = Seen::default();
        assert_eq!(seen.new_in_trees(&all, |p| p.pid == 5), vec![5, 6]);
    }
}
