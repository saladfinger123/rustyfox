use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxChangeEvent {
    pub account_id: String,
    pub newly_fetched_inbox_ids: Vec<String>,
    pub messages_fetched: usize,
}

#[derive(Clone)]
pub struct McpEventBus {
    tx: broadcast::Sender<MailboxChangeEvent>,
}

impl Default for McpEventBus {
    fn default() -> Self {
        Self::new(256)
    }
}

impl McpEventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(16));
        Self { tx }
    }

    pub fn publish(&self, evt: MailboxChangeEvent) {
        let _ = self.tx.send(evt);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<MailboxChangeEvent> {
        self.tx.subscribe()
    }
}
