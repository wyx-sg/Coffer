"""drop ``scheduled_task_runs``

Scheduled tasks are removed (OpenSpec change
``remove-scheduled-tasks-and-clis``): the table and its two indexes go. The
retention policy row in ``local/retention.json`` is forgotten by the existing
retired-policy cleanup, so nothing is removed here.

``downgrade()`` recreates the empty table and its indexes as ``0156`` left
them. The deleted run rows are NOT restored.

Revision ID: 0157
Revises: 0156
Create Date: 2026-12-18
"""

from __future__ import annotations

from collections.abc import Sequence

import sqlalchemy as sa
from alembic import op

revision: str = "0157"
down_revision: str | None = "0156"
branch_labels: str | Sequence[str] | None = None
depends_on: str | Sequence[str] | None = None


def upgrade() -> None:
    op.drop_index("idx_scheduled_task_runs_task", table_name="scheduled_task_runs")
    op.drop_index("idx_scheduled_task_runs_started", table_name="scheduled_task_runs")
    op.drop_table("scheduled_task_runs")


def downgrade() -> None:
    op.create_table(
        "scheduled_task_runs",
        sa.Column("run_id", sa.String(), nullable=False),
        sa.Column("task_uid", sa.String(), nullable=False),
        sa.Column("task_name", sa.String(), nullable=False),
        sa.Column("due_at", sa.TIMESTAMP(timezone=True), nullable=False),
        sa.Column("catch_up", sa.Boolean(), nullable=False),
        sa.Column("trigger", sa.String(), nullable=False),
        sa.Column("started_at", sa.TIMESTAMP(timezone=True), nullable=False),
        sa.Column("finished_at", sa.TIMESTAMP(timezone=True), nullable=True),
        sa.Column("outcome", sa.String(), nullable=False),
        sa.Column("reason", sa.Text(), nullable=False),
        sa.Column("conversation_id", sa.String(), nullable=False),
        sa.PrimaryKeyConstraint("run_id"),
    )
    op.create_index(
        "idx_scheduled_task_runs_task", "scheduled_task_runs", ["task_uid", "started_at"]
    )
    op.create_index("idx_scheduled_task_runs_started", "scheduled_task_runs", ["started_at"])
