package com.example.bytorrent.ui;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.AttributeSet;
import android.view.View;

import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;

import com.example.bytorrent.R;

/**
 * Flud-inspired visual Piece Map Grid rendering real out-of-order / streaming piece bitmaps
 * (`'2'` = verified, `'1'` = partial/in-flight, `'0'` = missing).
 */
public class PieceMapView extends View {

    private final Paint verifiedPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint activePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint emptyPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF cellRect = new RectF();

    private String pieceBitmap = "";
    private int totalDisplayCells = 120;
    private int verifiedCells = 0;
    private boolean downloading = false;

    public PieceMapView(Context context) {
        super(context);
        init(context);
    }

    public PieceMapView(Context context, @Nullable AttributeSet attrs) {
        super(context, attrs);
        init(context);
    }

    private void init(Context context) {
        verifiedPaint.setColor(ContextCompat.getColor(context, R.color.bt_wifi));
        activePaint.setColor(ContextCompat.getColor(context, R.color.bt_cell));
        emptyPaint.setColor(ContextCompat.getColor(context, R.color.bt_track_neutral));
    }

    public void setPieceState(int verifiedCount, int targetPieces, boolean isDownloading) {
        setPieceBitmap("", verifiedCount, targetPieces, isDownloading);
    }

    public void setPieceBitmap(@Nullable String bitmap, int verifiedCount, int targetPieces, boolean isDownloading) {
        this.pieceBitmap = bitmap != null ? bitmap : "";
        if (!this.pieceBitmap.isEmpty()) {
            this.totalDisplayCells = this.pieceBitmap.length();
        } else {
            int safeTarget = Math.max(1, targetPieces);
            this.totalDisplayCells = Math.min(safeTarget, 120);
        }
        this.verifiedCells = Math.min(totalDisplayCells, Math.max(0, verifiedCount));
        this.downloading = isDownloading;
        requestLayout();
        invalidate();
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int w = MeasureSpec.getSize(widthMeasureSpec);
        int cols = 20;
        int rows = Math.max(1, (totalDisplayCells + cols - 1) / cols);
        float density = getResources().getDisplayMetrics().density;
        int desiredH = Math.round(rows * (14 * density));
        setMeasuredDimension(w, Math.max(desiredH, Math.round(48 * density)));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        int cols = 20;
        float gap = 4 * getResources().getDisplayMetrics().density;
        float cellW = (getWidth() - (cols - 1) * gap) / cols;
        float radius = 3 * getResources().getDisplayMetrics().density;

        boolean hasBitmap = !pieceBitmap.isEmpty();
        for (int i = 0; i < totalDisplayCells; i++) {
            int col = i % cols;
            int row = i / cols;
            float left = col * (cellW + gap);
            float top = row * (cellW + gap);
            cellRect.set(left, top, left + cellW, top + cellW);

            Paint p;
            if (hasBitmap) {
                char c = pieceBitmap.charAt(i);
                p = c == '2' ? verifiedPaint : (c == '1' ? activePaint : emptyPaint);
            } else {
                p = i < verifiedCells ? verifiedPaint
                        : (downloading && i == verifiedCells ? activePaint : emptyPaint);
            }
            canvas.drawRoundRect(cellRect, radius, radius, p);
        }
    }
}
