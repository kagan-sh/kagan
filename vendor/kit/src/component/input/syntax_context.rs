use std::rc::Rc;

use crate::base::input::SyntaxContextProvider;

pub(crate) fn syntax_context_provider(_language: &str) -> Option<Rc<dyn SyntaxContextProvider>> {
    None
}
