use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    Running,
    Verified,
    Blocked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub id: String,
    pub title: String,
    pub status: ItemStatus,
    pub acceptance: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub items: Vec<PlanItem>,
}

impl Plan {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn update(&mut self, new_items: Vec<PlanItem>) {
        self.items = new_items;
    }

    pub fn render_summary(&self) -> String {
        if self.items.is_empty() {
            return "No active plan.".to_string();
        }

        let mut out = String::new();
        for item in &self.items {
            let status_icon = match item.status {
                ItemStatus::Pending => "[ ]",
                ItemStatus::Running => "[>]",
                ItemStatus::Verified => "[x]",
                ItemStatus::Blocked => "[!]",
                ItemStatus::Failed => "[-]",
            };
            out.push_str(&format!(
                "  {} {}: {} ({:?})\n",
                status_icon, item.id, item.title, item.status
            ));
            if let Some(acc) = &item.acceptance {
                out.push_str(&format!("      Criterion: {acc}\n"));
            }
        }
        out
    }
}
