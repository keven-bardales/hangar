//! The agent's task list, from its `TodoWrite` calls: each call writes the whole list again,
//! so the newest call is the list as it stands.

use hangar_chat::{Step, TurnId};

use super::Thread;

/// Where a task is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Working,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub said: String,
    pub status: Status,
}

/// The tasks of one `TodoWrite` call's arguments.
pub fn parse(input: &str) -> Option<Vec<Todo>> {
    let value: serde_json::Value = serde_json::from_str(input).ok()?;
    let todos = value.get("todos")?.as_array()?;
    let read = todos
        .iter()
        .filter_map(|todo| {
            let status = match todo.get("status")?.as_str()? {
                "completed" => Status::Done,
                "in_progress" => Status::Working,
                _ => Status::Pending,
            };
            // The present-tense form says what is happening while it runs.
            let form = if status == Status::Working { "activeForm" } else { "content" };
            let said = todo
                .get(form)
                .or_else(|| todo.get("content"))
                .and_then(|s| s.as_str())?
                .trim()
                .to_string();
            Some(Todo { said, status })
        })
        .collect();
    Some(read)
}

/// The newest task list of the conversation and the turn that wrote it.
pub fn latest(thread: &Thread) -> Option<(TurnId, Vec<Todo>)> {
    thread.turns.iter().rev().find_map(|view| {
        let input = view.turn.steps.iter().rev().find_map(|step| match step {
            Step::Tool(tool) if tool.name == "TodoWrite" => Some(&tool.input),
            _ => None,
        })?;
        Some((view.id, parse(input)?))
    })
}

/// "2/5": done of all.
pub fn progress(todos: &[Todo]) -> String {
    let done = todos.iter().filter(|t| t.status == Status::Done).count();
    format!("{done}/{}", todos.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_todo_write_reads_as_tasks_with_their_state() {
        let todos = parse(
            r#"{"todos":[
                {"content":"Leer","status":"completed","activeForm":"Leyendo"},
                {"content":"Cambiar","status":"in_progress","activeForm":"Cambiando"},
                {"content":"Probar","status":"pending","activeForm":"Probando"}]}"#,
        )
        .expect("read");
        assert_eq!(todos[0], Todo { said: "Leer".into(), status: Status::Done });
        assert_eq!(todos[1].said, "Cambiando", "the one running says what it is doing");
        assert_eq!(todos[2].status, Status::Pending);
        assert_eq!(progress(&todos), "1/3");
        assert_eq!(parse("{}"), None);
    }
}
