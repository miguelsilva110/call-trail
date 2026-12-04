package orders

type Store interface {
	Save(id string) error
	Find(id string) string
}

type Service struct {
	store Store
}

func NewService(s Store) *Service {
	return &Service{store: s}
}

func (s *Service) Find(id string) string {
	return s.store.Find(id)
}

func (s *Service) Create(id string) error {
	if id == "" {
		return nil
	}
	return s.store.Save(id)
}
