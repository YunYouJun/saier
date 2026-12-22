using Microsoft.UI.Input;
using Microsoft.UI.Xaml.Controls;

namespace SaierWin.Controls;

/// <summary>
/// Thin <see cref="Grid"/> wrapper exposing <c>ProtectedCursor</c> safely so the canvas viewport
/// can switch between crosshair, hand, and horizontal resize cursors dynamically.
/// </summary>
public sealed partial class CanvasCursorHost : Grid
{
    private InputSystemCursorShape? _currentShape;

    public void SetCursorShape(InputSystemCursorShape? shape)
    {
        if (_currentShape == shape)
        {
            return;
        }
        _currentShape = shape;
        ProtectedCursor = shape is { } s ? InputSystemCursor.Create(s) : null;
    }
}
