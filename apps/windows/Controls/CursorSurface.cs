using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;

namespace SaierWin.Controls;

/// <summary>
/// Thin <see cref="Grid"/> wrapper exposing <c>ProtectedCursor</c> via a CLR property so
/// draggable panel headers, floating resize grips, and dock splitters can declare semantic
/// cursors directly in XAML or code-behind.
/// </summary>
public sealed partial class CursorSurface : Grid
{
    private InputSystemCursorShape? _appliedShape;
    private InputSystemCursor? _ownedCursor;

    public InputSystemCursorShape CursorShape
    {
        get => _appliedShape ?? InputSystemCursorShape.Arrow;
        set => SetCursorShape(value);
    }

    public void SetCursorShape(InputSystemCursorShape? shape)
    {
        if (_appliedShape == shape)
        {
            return;
        }
        var oldCursor = _ownedCursor;
        _appliedShape = shape;
        _ownedCursor = shape is { } s ? InputSystemCursor.Create(s) : null;
        ProtectedCursor = _ownedCursor;
        oldCursor?.Dispose();
    }
}
