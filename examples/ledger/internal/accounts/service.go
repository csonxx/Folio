package accounts

import (
	"context"
	"errors"
	"time"
)

var ErrNotFound = errors.New("account not found")

type Account struct {
	ID        string
	Balance   int64
	UpdatedAt time.Time
}

type Repository interface {
	FindByID(ctx context.Context, id string) (*Account, error)
}

type Service struct {
	repo Repository
}

func NewService(repo Repository) *Service {
	return &Service{repo: repo}
}

func (s *Service) Balance(ctx context.Context, id string) (int64, error) {
	account, err := s.repo.FindByID(ctx, id)
	if err != nil {
		return 0, err
	}
	return account.Balance, nil
}
