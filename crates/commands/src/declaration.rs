//! Group built-in declarations by feature. Runtime-owned IDs use Registry::register_named.

/// Declare typed constants and a registrar for one feature. Pass any number of declarations.
/// Each definition goes through the same checks as `Registry::register`.
#[macro_export]
macro_rules! declare_commands {
    (
        $visibility:vis fn $register:ident($registry:ident: &mut $table:ty) {
            $(
                $(#[$meta:meta])*
                $scope:vis const $key:ident: Command<$args:ty, $result:ty> = $id:literal {
                    definition: $definition:expr,
                    available: $available:expr,
                    handler: $handler:expr $(,)?
                }
            )+
        }
    ) => {
        $(
            $(#[$meta])*
            $scope const $key: $crate::Command<$args, $result> = $crate::Command::new($id);
        )+

        $visibility fn $register($registry: &mut $table) -> $crate::CommandResult<()> {
            $(
                $registry.register($key, $definition, $available, $handler)?;
            )+
            Ok(())
        }
    };
}
