// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

/// Qwen ChatML: each turn is `<|im_start|>role\ncontent<|im_end|>\n`, ending with an open assistant turn.
pub fn render_chatml(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for m in messages {
        out.push_str(&format!(
            "<|im_start|>{}\n{}<|im_end|>\n",
            m.role.name(),
            m.content
        ));
    }
    out.push_str("<|im_start|>assistant\n");
    out
}

/// Gemma turns: `<start_of_turn>role\ncontent<end_of_turn>\n`, the assistant being called `model`. A
/// leading system message is folded into the first user turn. The text starts with `<bos>` and ends
/// with an open model turn.
pub fn render_gemma(messages: &[ChatMessage]) -> String {
    let mut out = String::from("<bos>");
    let (system, turns) = match messages.split_first() {
        Some((first, rest)) if first.role == Role::System => (Some(first.content.trim()), rest),
        _ => (None, messages),
    };
    for (index, m) in turns.iter().enumerate() {
        let role = if m.role == Role::Assistant {
            "model"
        } else {
            "user"
        };
        out.push_str("<start_of_turn>");
        out.push_str(role);
        out.push('\n');
        if let (0, Some(system)) = (index, system) {
            out.push_str(system);
            out.push_str("\n\n");
        }
        out.push_str(m.content.trim());
        out.push_str("<end_of_turn>\n");
    }
    out.push_str("<start_of_turn>model\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_turns_and_opens_the_assistant() {
        let text = render_chatml(&[
            ChatMessage {
                role: Role::System,
                content: "Be brief.".into(),
            },
            ChatMessage {
                role: Role::User,
                content: "Hi".into(),
            },
        ]);
        assert_eq!(
            text,
            "<|im_start|>system\nBe brief.<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn renders_gemma_turns_with_the_system_text_in_the_first_user_turn() {
        let text = render_gemma(&[
            ChatMessage {
                role: Role::System,
                content: "Be brief.".into(),
            },
            ChatMessage {
                role: Role::User,
                content: " Hi ".into(),
            },
            ChatMessage {
                role: Role::Assistant,
                content: "Hello".into(),
            },
            ChatMessage {
                role: Role::User,
                content: "Bye".into(),
            },
        ]);
        assert_eq!(
            text,
            "<bos><start_of_turn>user\nBe brief.\n\nHi<end_of_turn>\n<start_of_turn>model\nHello<end_of_turn>\n<start_of_turn>user\nBye<end_of_turn>\n<start_of_turn>model\n"
        );
    }
}
